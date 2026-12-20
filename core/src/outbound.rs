//! Resolve once, validate the entire answer set and pin it for this connection.
//! Every redirect must pass through this policy again.
use std::{
    env, fs, io,
    net::{IpAddr, SocketAddr},
    time::Duration,
};

pub fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => !matches!(
            v.octets(),
            [0 | 10 | 127 | 224..=255, ..]
                | [100, 64..=127, ..]
                | [169, 254, ..]
                | [172, 16..=31, ..]
                | [192, 0, 0 | 2, _]
                | [192, 88, 99, _]
                | [192, 168, ..]
                | [198, 18 | 19, ..]
                | [198, 51, 100, _]
                | [203, 0, 113, _]
                | [168, 63, 129, 16]
        ),
        IpAddr::V6(v) => {
            let [a, b, ..] = v.segments();
            (0x2000..=0x3fff).contains(&a)
                && !matches!(
                    (a, b),
                    (0x2001, 0..=0x1ff | 0xdb8) | (0x2002, _) | (0x3fff, 0..=0xff)
                )
        }
    }
}
fn refused() -> io::Error {
    io::ErrorKind::PermissionDenied.into()
}

fn check(addresses: &[SocketAddr], blocked: &[IpAddr]) -> io::Result<()> {
    if addresses.is_empty() {
        return Err(io::ErrorKind::NotFound.into());
    }
    if addresses.len() > 64
        || addresses
            .iter()
            .any(|addr| !public(addr.ip()) || blocked.contains(&addr.ip()))
    {
        return Err(refused());
    }
    Ok(())
}

fn host_addresses(contents: &str) -> io::Result<Vec<IpAddr>> {
    let addresses = contents
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .map(|s| s.parse().map_err(|_| refused()))
        .collect::<io::Result<Vec<_>>>()?;
    if addresses.is_empty() {
        return Err(refused());
    }
    Ok(addresses)
}

pub async fn resolve(host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    let host = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host);
    let name = host.trim_end_matches('.').to_ascii_lowercase();
    if port == 0
        || name.is_empty()
        || name.len() > 253
        || name.contains(['%', '/', '@', '\\'])
        || name == "localhost"
        || name.ends_with(".localhost")
        || name.ends_with(".local")
        || env::var("ENGICLOUD_DOMAIN").is_ok_and(|v| name.eq_ignore_ascii_case(&v))
    {
        return Err(refused());
    }
    let addresses: Vec<_> = tokio::net::lookup_host((host, port)).await?.collect();
    let blocked = match env::var_os("ENGICLOUD_HOST_ADDRESSES") {
        Some(path) => host_addresses(&fs::read_to_string(path)?)?,
        None => vec![],
    };
    check(&addresses, &blocked)?;
    Ok(addresses)
}

pub async fn client(url: &reqwest::Url, timeout: Duration) -> io::Result<reqwest::Client> {
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(refused());
    }
    let host = url.host_str().ok_or_else(refused)?;
    let addrs = resolve(host, url.port_or_known_default().ok_or_else(refused)?).await?;
    reqwest::Client::builder()
        .no_proxy()
        .tls_info(true)
        .redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs(host, &addrs)
        .timeout(timeout)
        .build()
        .map_err(|_| refused())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn rejects_special_addresses_and_mixed_dns() {
        for s in [
            "127.0.0.1",
            "0.0.0.0",
            "10.0.0.2",
            "169.254.169.254",
            "100.100.100.200",
            "168.63.129.16",
            "::1",
            "::ffff:127.0.0.1",
            "64:ff9b::a00:1",
            "2002:7f00:1::",
            "fc00::1",
            "fe80::1",
        ] {
            assert!(!public(s.parse().unwrap()), "{s}");
        }
        let ok = "8.8.8.8:443".parse().unwrap();
        assert!(check(&[ok], &[]).is_ok());
        assert!(check(&[ok], &host_addresses("10.20.30.40,8.8.8.8,::1\n").unwrap()).is_err());
        assert!(check(&[ok, "192.168.1.10:443".parse().unwrap()], &[]).is_err());
        assert!(host_addresses("bad,::1").is_err());
        assert!(host_addresses(" , ").is_err());
        for raw in [
            "http://0x7f000001",
            "https://[::1]/",
            "https://user@localhost/",
            "https://2130706433/",
        ] {
            assert!(client(&raw.parse().unwrap(), Duration::from_secs(1))
                .await
                .is_err());
        }
    }
}
