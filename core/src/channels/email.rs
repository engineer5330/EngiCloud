use super::*;
use lettre::{
    message::{Mailbox, MultiPart},
    transport::smtp::{
        authentication::Credentials as Login,
        client::{Tls, TlsParameters},
    },
    Address, AsyncSmtpTransport, AsyncTransport, Tokio1Executor,
};

pub fn validate(cfg: &Channel) -> Result<()> {
    if cfg.host.is_empty()
        || !cfg
            .host
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.' | b':'))
        || cfg.host.parse().is_ok_and(|ip| !outbound::public(ip))
        || cfg.host.eq_ignore_ascii_case("localhost")
        || cfg.port == 0
        || cfg.username.is_empty()
        || !matches!(cfg.tls.as_str(), "tls" | "starttls")
        || cfg.from.parse::<Address>().is_err()
        || !(1..=64).contains(&cfg.emails.len())
        || cfg
            .emails
            .iter()
            .any(|s| s.len() > 254 || s.parse::<Address>().is_err())
    {
        return Err(BAD);
    }
    Ok(())
}
fn render(text: &str) -> String {
    let content = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\n', "<br>");
    format!("<!DOCTYPE html><html><head><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"></head><body style=\"background:#f4f6f9;font:16px/1.6 system-ui,sans-serif;color:#18202b;padding:12px\"><div style=\"max-width:560px;margin:auto;background:white;border-top:4px solid #4169dc;border-radius:12px;padding:24px;overflow-wrap:anywhere\"><strong>EngiCloud</strong><p>{content}</p></div></body></html>")
}
fn transport(
    cfg: &Channel,
    password: &str,
    ip: std::net::IpAddr,
) -> std::result::Result<AsyncSmtpTransport<Tokio1Executor>, SendError> {
    let params = TlsParameters::new(cfg.host.clone()).map_err(|_| SendError::permanent("tls"))?;
    Ok(with_tls(cfg, password, ip, params))
}
fn with_tls(
    cfg: &Channel,
    password: &str,
    ip: std::net::IpAddr,
    params: TlsParameters,
) -> AsyncSmtpTransport<Tokio1Executor> {
    let tls = if cfg.tls == "starttls" {
        Tls::Required(params)
    } else {
        Tls::Wrapper(params)
    };
    // Pin the validated address. SNI and certificate checks use the original host.
    AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(ip.to_string())
        .port(cfg.port)
        .tls(tls)
        .timeout(Some(Duration::from_millis(cfg.timeout_ms)))
        .credentials(Login::new(cfg.username.clone(), password.into()))
        .build()
}
fn compose(cfg: &Channel, m: Message<'_>) -> std::result::Result<lettre::Message, SendError> {
    lettre::Message::builder()
        .from(Mailbox::new(
            Some(cfg.sender.clone()),
            cfg.from
                .parse()
                .map_err(|_| SendError::permanent("sender"))?,
        ))
        .to(Mailbox::new(
            None,
            m.recipient
                .parse()
                .map_err(|_| SendError::permanent("recipient"))?,
        ))
        .subject(format!(
            "EngiCloud · {}",
            m.text.lines().next().unwrap_or("Alert")
        ))
        .multipart(MultiPart::alternative_plain_html(
            m.text.to_owned(),
            render(m.text),
        ))
        .map_err(|_| SendError::permanent("template"))
}
pub async fn send(cfg: &Channel, password: &str, m: Message<'_>) -> Sent {
    let ip = outbound::resolve(&cfg.host, cfg.port).await.map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            SendError::permanent("blocked")
        } else {
            SendError::temporary("dns")
        }
    })?[0]
        .ip();
    let email = compose(cfg, m)?;
    transport(cfg, password, ip)?
        .send(email)
        .await
        .map_err(|e| {
            if e.is_tls() {
                SendError::permanent("tls")
            } else if e.is_permanent() {
                SendError::permanent("smtpRejected")
            } else if e.is_timeout() {
                SendError::temporary("timeout")
            } else {
                SendError::temporary("smtp")
            }
        })?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn refuses_plaintext_downgrade() {
        assert!(!render("<script>").contains("<script>"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
            let (mut socket, _) = listener.accept().await.unwrap();
            socket.write_all(b"220 local SMTP\r\n").await.unwrap();
            let mut s = String::new();
            let mut reader = BufReader::new(socket);
            reader.read_line(&mut s).await.unwrap();
            assert!(s.starts_with("EHLO"));
            reader
                .get_mut()
                .write_all(b"250-local\r\n250 AUTH PLAIN\r\n")
                .await
                .unwrap();
            let _ = reader.read_line(&mut s).await;
            assert!(!s.contains("AUTH "));
        });
        let cfg=serde_json::from_value(json!({"kind":"email","name":"local","enabled":true,"locale":"en","retries":1,"timeoutMs":1500,"tls":"starttls","host":"example.org","username":"test","port":addr.port()})).unwrap();
        assert!(transport(&cfg, &secret(), addr.ip())
            .unwrap()
            .test_connection()
            .await
            .is_err());
        server.await.unwrap();
    }
    #[tokio::test]
    async fn authenticated_local_tls_receiver_gets_both_alternatives() {
        use lettre::transport::smtp::client::Certificate;
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let cert = rcgen::generate_simple_self_signed(vec!["smtp.example.test".into()]).unwrap();
        let trusted = Certificate::from_der(cert.cert.der().to_vec()).unwrap();
        let server = rustls::ServerConfig::builder_with_provider(crate::monitors::provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![cert.cert.der().clone()],
                rustls::pki_types::PrivatePkcs8KeyDer::from(cert.key_pair.serialize_der()).into(),
            )
            .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let receiver = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let tls = tokio_rustls::TlsAcceptor::from(std::sync::Arc::new(server));
            let mut reader = BufReader::new(tls.accept(socket).await.unwrap());
            reader
                .get_mut()
                .write_all(b"220 local SMTP\r\n")
                .await
                .unwrap();
            for (prefix, reply) in [
                ("EHLO", "250-local\r\n250 AUTH PLAIN\r\n"),
                ("AUTH PLAIN", "235 OK\r\n"),
                ("MAIL FROM:", "250 OK\r\n"),
                ("RCPT TO:", "250 OK\r\n"),
                ("DATA", "354 Go ahead\r\n"),
            ] {
                let mut line = String::new();
                reader.read_line(&mut line).await.unwrap();
                assert!(line.starts_with(prefix));
                reader.get_mut().write_all(reply.as_bytes()).await.unwrap();
            }
            let mut data = String::new();
            while !data.ends_with("\r\n.\r\n") {
                assert!(reader.read_line(&mut data).await.unwrap() > 0 && data.len() < 65536);
            }
            assert!(data.contains("multipart/alternative"));
            assert!(data.contains("text/plain") && data.contains("text/html"));
            reader
                .get_mut()
                .write_all(b"250 Accepted\r\n")
                .await
                .unwrap();
            let mut quit = String::new();
            if reader.read_line(&mut quit).await.is_ok() && quit.starts_with("QUIT") {
                let _ = reader.get_mut().write_all(b"221 Bye\r\n").await;
            }
        });
        let cfg: Channel=serde_json::from_value(json!({"kind":"email","name":"local","enabled":true,"locale":"en","retries":1,"timeoutMs":5000,"tls":"tls","host":"smtp.example.test","username":"test","port":addr.port(),"sender":"EngiCloud","from":"test@example.test","emails":["owner@example.test"]})).unwrap();
        let params = TlsParameters::builder(cfg.host.clone())
            .add_root_certificate(trusted)
            .build()
            .unwrap();
        let msg = Message {
            delivery: "test",
            recipient: &cfg.emails[0],
            payload: &Value::Null,
            text: "EngiCloud · Local test",
            locale: "en",
            phase: "test",
        };
        let smtp = with_tls(&cfg, &secret(), addr.ip(), params);
        smtp.send(compose(&cfg, msg).unwrap()).await.unwrap();
        drop(smtp);
        tokio::time::timeout(Duration::from_secs(5), receiver)
            .await
            .unwrap()
            .unwrap();
    }
}
