use super::*;
use crate::outbound;
use axum::body::Bytes;
use hickory_resolver::{proto::rr::RecordType, TokioAsyncResolver};
use http_body_util::{BodyExt, Empty};
use hyper::{
    client::conn::http1,
    header::{HOST, LOCATION},
    Request,
};
use hyper_util::rt::TokioIo;
use reqwest::Url;
use std::{
    io,
    net::SocketAddr,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
};

type Check<T = ()> = Result<T, &'static str>;
const BODY_LIMIT: usize = 256 * 1024;

async fn addresses(host: &str, port: u16) -> Check<Vec<SocketAddr>> {
    outbound::resolve(host, port)
        .await
        .map_err(|e| match e.kind() {
            io::ErrorKind::PermissionDenied => "blocked",
            _ => "dns",
        })
}
pub(super) async fn connect(peers: &[SocketAddr]) -> Check<TcpStream> {
    let stream = TcpStream::connect(peers)
        .await
        .map_err(|e| match e.kind() {
            io::ErrorKind::ConnectionRefused => "refused",
            io::ErrorKind::TimedOut => "timeout",
            _ => "unexpected",
        })?;
    if !stream.peer_addr().is_ok_and(|addr| peers.contains(&addr)) {
        return Err("blocked");
    }
    Ok(stream)
}

fn verify_body(cfg: &Config, body: &[u8]) -> Check {
    if !cfg.text.is_empty()
        && !body
            .windows(cfg.text.len())
            .any(|s| s == cfg.text.as_bytes())
    {
        return Err("mismatch");
    }
    if !cfg.json_field.is_empty() {
        let value: serde_json::Value = serde_json::from_slice(body).map_err(|_| "mismatch")?;
        let mut field = &value;
        for key in cfg.json_field.split('.') {
            field = if field.is_array() {
                field.get(key.parse::<usize>().map_err(|_| "mismatch")?)
            } else {
                field.get(key)
            }
            .ok_or("mismatch")?;
        }
        if !cfg.json_value.is_empty()
            && field.as_str() != Some(cfg.json_value.as_str())
            && serde_json::from_str::<serde_json::Value>(&cfg.json_value)
                .ok()
                .as_ref()
                != Some(field)
        {
            return Err("mismatch");
        }
    }
    Ok(())
}

pub(super) async fn http<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    url: &Url,
    cfg: &Config,
    result: &mut Observation,
    hop: u8,
) -> Check<Option<Url>> {
    let host = url.host_str().ok_or("unexpected")?;
    let authority = url
        .port()
        .map_or_else(|| host.to_owned(), |p| format!("{host}:{p}"));
    let request = Request::builder()
        .method(cfg.method.as_str())
        .uri(url.path())
        .header(HOST, authority)
        .header("connection", "close")
        .header(
            "user-agent",
            concat!("EngiCloud/", env!("CARGO_PKG_VERSION")),
        )
        .body(Empty::<Bytes>::new())
        .map_err(|_| "unexpected")?;
    let (mut sender, driver) = http1::Builder::new()
        .max_buf_size(32 * 1024)
        .max_headers(64)
        .handshake(TokioIo::new(stream))
        .await
        .map_err(|_| "unexpected")?;
    let send = async {
        let response = sender
            .send_request(request)
            .await
            .map_err(|_| "unexpected")?;
        let code = response.status();
        result.code = Some(code.as_u16());
        if matches!(code.as_u16(), 301 | 302 | 303 | 307 | 308) && cfg.redirects > 0 {
            if hop >= cfg.redirects {
                return Err("redirects");
            }
            let location = response
                .headers()
                .get(LOCATION)
                .and_then(|h| h.to_str().ok())
                .ok_or("unexpected")?;
            let next = url.join(location).map_err(|_| "unexpected")?;
            if !config::valid_url(&next) || (url.scheme() == "https" && next.scheme() != "https") {
                return Err("blocked");
            }
            return Ok(Some(next));
        }
        if !cfg.codes.contains(&code.as_u16()) {
            return Err(if code.is_client_error() {
                "http4xx"
            } else if code.is_server_error() {
                "http5xx"
            } else {
                "unexpected"
            });
        }
        if !cfg.text.is_empty() || !cfg.json_field.is_empty() {
            let mut body = response.into_body();
            let mut data = Vec::new();
            while let Some(frame) = body.frame().await {
                if let Ok(chunk) = frame.map_err(|_| "unexpected")?.into_data() {
                    if data.len() + chunk.len() > BODY_LIMIT {
                        return Err("unexpected");
                    }
                    data.extend_from_slice(&chunk);
                }
            }
            verify_body(cfg, &data)?;
        }
        Ok(None)
    };
    tokio::pin!(send);
    // Drive the socket in this task so timeout, cancellation and body limits
    // also tear down the HTTP connection, including a stalled peer.
    tokio::select! {
        value=&mut send=>value,
        _=driver=>send.await
    }
}

fn normalize(kind: RecordType, raw: String) -> String {
    if kind == RecordType::TXT {
        raw
    } else {
        raw.trim_end_matches('.').to_ascii_lowercase()
    }
}
pub(super) async fn dns(
    cfg: &Config,
    result: &mut Observation,
    resolver: &TokioAsyncResolver,
) -> Check {
    let kind = cfg.dns_type.parse::<RecordType>().map_err(|_| "dns")?;
    let name = format!("{}.", cfg.address.trim_end_matches('.'));
    let answer = resolver.lookup(name, kind).await.map_err(|_| "dns")?;
    let mut records = Vec::new();
    for item in answer.iter().filter(|r| r.record_type() == kind) {
        let value = normalize(kind, item.to_string());
        if records.len() >= 32 || value.len() > 1024 {
            return Err("unexpected");
        }
        if matches!(kind, RecordType::A | RecordType::AAAA)
            && !value.parse().is_ok_and(outbound::public)
        {
            return Err("blocked");
        }
        records.push(value);
    }
    records.sort_unstable();
    records.dedup();
    if records.is_empty() {
        return Err("dns");
    }
    let matches = cfg
        .expected
        .iter()
        .all(|expected| records.contains(&normalize(kind, expected.clone())));
    result.records = Some(records);
    if matches {
        Ok(())
    } else {
        Err("mismatch")
    }
}

#[cfg(target_os = "linux")]
fn ping_socket() -> io::Result<std::net::UdpSocket> {
    use nix::libc;
    use std::os::fd::FromRawFd;
    // Linux ping sockets permit ICMP echo only. Never use raw sockets or
    // escalate privileges. The kernel controls access via ping_group_range.
    let flags = libc::SOCK_DGRAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK;
    // SAFETY: no pointers are passed, ownership of the new descriptor is
    // transferred to UdpSocket exactly once, only on success.
    let fd = unsafe { libc::socket(libc::AF_INET, flags, libc::IPPROTO_ICMP) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { std::net::UdpSocket::from_raw_fd(fd) })
}
#[cfg(not(target_os = "linux"))]
fn ping_socket() -> io::Result<std::net::UdpSocket> {
    Err(io::ErrorKind::Unsupported.into())
}
pub(super) fn ping_supported() -> bool {
    ping_socket().is_ok()
}

async fn ping(host: &str) -> Check {
    let endpoint = addresses(host, 1)
        .await?
        .into_iter()
        .find(SocketAddr::is_ipv4)
        .ok_or("unsupported")?;
    let socket = tokio::net::UdpSocket::from_std(ping_socket().map_err(|_| "unsupported")?)
        .map_err(|_| "unsupported")?;
    let mut packet = [0u8; 24];
    packet[0] = 8;
    getrandom::fill(&mut packet[6..]).map_err(|_| "unexpected")?;
    // The kernel fills the identifier and checksum on a datagram ping socket.
    socket
        .send_to(&packet, SocketAddr::new(endpoint.ip(), 0))
        .await
        .map_err(|_| "unexpected")?;
    let mut reply = [0u8; 64];
    let (n, peer) = socket
        .recv_from(&mut reply)
        .await
        .map_err(|_| "unexpected")?;
    if peer.ip() != endpoint.ip()
        || n != packet.len()
        || reply[..2] != [0, 0]
        || reply[6..n] != packet[6..]
    {
        return Err("unexpected");
    }
    Ok(())
}
async fn perform(cfg: &Config, result: &mut Observation) -> Check {
    if cfg.kind == "dns" {
        let (config, mut options) =
            hickory_resolver::system_conf::read_system_conf().map_err(|_| "dns")?;
        options.use_hosts_file = false;
        return dns(cfg, result, &TokioAsyncResolver::tokio(config, options)).await;
    }
    if cfg.kind == "icmp" {
        return ping(&cfg.address).await;
    }
    let mut url = if matches!(cfg.kind.as_str(), "http" | "https") {
        Some(Url::parse(&cfg.address).map_err(|_| "unexpected")?)
    } else {
        None
    };
    for hop in 0..=cfg.redirects {
        let (host, port, tls) = match &url {
            Some(u) => (
                u.host_str().ok_or("blocked")?,
                u.port_or_known_default().ok_or("blocked")?,
                u.scheme() == "https",
            ),
            None => (
                cfg.address.as_str(),
                cfg.port.unwrap_or(443),
                cfg.kind == "tls",
            ),
        };
        let stream = connect(&addresses(host, port).await?).await?;
        let next = if tls {
            let roots =
                rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            let stream =
                certificate::handshake(stream, host.trim_matches(['[', ']']), cfg, result, roots)
                    .await?;
            let Some(current) = &url else { return Ok(()) };
            http(stream, current, cfg, result, hop).await?
        } else {
            let Some(current) = &url else { return Ok(()) };
            http(stream, current, cfg, result, hop).await?
        };
        let Some(next) = next else { return Ok(()) };
        result.code = None;
        url = Some(next);
    }
    Err("redirects")
}
pub(super) async fn check(cfg: &Config) -> Observation {
    let mut result = Observation::default();
    let start = Instant::now();
    let limit = Duration::from_millis(cfg.timeout_ms as u64);
    result.error = tokio::time::timeout(limit, perform(cfg, &mut result))
        .await
        .unwrap_or(Err("timeout"))
        .err();
    result.response = Some(start.elapsed().as_millis() as i64);
    result
}
