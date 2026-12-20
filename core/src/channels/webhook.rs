use super::*;
use ring::hmac;
use std::fmt::Write;

pub fn validate(raw: &str, key: &str) -> Result<()> {
    let url = reqwest::Url::parse(raw).map_err(|_| BAD)?;
    let host = url.host_str().ok_or(BAD)?.trim_matches(['[', ']']);
    if key.len() < 16
        || url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.port() == Some(0)
        || host.trim_end_matches('.').eq_ignore_ascii_case("localhost")
        || host.parse().is_ok_and(|ip| !outbound::public(ip))
    {
        return Err(BAD);
    }
    Ok(())
}

fn sign(secret: &str, id: &str, timestamp: i64, body: &[u8]) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let mut mac = hmac::Context::with_key(&key);
    mac.update(format!("{timestamp}.{id}.").as_bytes());
    mac.update(body);
    let mut signature = String::from("v1=");
    for byte in mac.sign().as_ref() {
        write!(signature, "{byte:02x}").unwrap()
    }
    signature
}

async fn post(
    client: reqwest::Client,
    url: reqwest::Url,
    key: &str,
    id: &str,
    body: Vec<u8>,
) -> Sent {
    if body.len() > 65536 {
        return Err(SendError::permanent("size"));
    }
    let timestamp = now() / 1000;
    let signature = sign(key, id, timestamp, &body);
    let response = client
        .post(url)
        .header("Content-Type", "application/json")
        .header("X-EngiCloud-Delivery", id)
        .header("X-EngiCloud-Timestamp", timestamp)
        .header("X-EngiCloud-Signature", signature)
        .body(body)
        .send()
        .await
        .map_err(|_| SendError::temporary("connection"))?;
    // No response body is needed, even on errors.
    let status = response.status();
    if status.is_success() {
        return Ok(());
    }
    if status.as_u16() == 429 {
        let seconds = response
            .headers()
            .get("retry-after")
            .and_then(|x| x.to_str().ok())
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(60);
        return Err(SendError {
            code: "rateLimit",
            retry_after: seconds.clamp(1, 86400) * 1000,
            permanent: false,
        });
    }
    if status.is_server_error() || status.as_u16() == 408 {
        Err(SendError::temporary("http5xx"))
    } else {
        Err(SendError::permanent("rejected"))
    }
}

pub async fn send(auth: &Credentials, m: Message<'_>, timeout: Duration) -> Sent {
    validate(&auth.url, &auth.secret).map_err(|_| SendError::permanent("blocked"))?;
    let url = reqwest::Url::parse(&auth.url).map_err(|_| SendError::permanent("url"))?;
    let client = outbound::client(&url, timeout).await.map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            SendError::permanent("blocked")
        } else {
            SendError::temporary("dns")
        }
    })?;
    post(
        client,
        url,
        &auth.secret,
        m.delivery,
        serde_json::to_vec(m.payload).map_err(|_| SendError::permanent("payload"))?,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn signs_exact_body_and_respects_retry_after() {
        let key = secret();
        assert!(validate("https://[::1]/", &key).is_err());
        assert!(validate("http://example.com/", &key).is_err());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap())
            .parse()
            .unwrap();
        let test_key = key.clone();
        let task = tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut data = vec![];
            while !data.ends_with(b"{}") {
                data.push(stream.read_u8().await.unwrap());
            }
            let request = String::from_utf8(data).unwrap();
            let time = request
                .lines()
                .find_map(|s| s.strip_prefix("x-engicloud-timestamp: "))
                .unwrap()
                .parse()
                .unwrap();
            assert!(request.contains(&sign(&test_key, "id", time, b"{}")));
            assert!(!request.contains(&test_key));
            stream.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 90\r\nContent-Length: 0\r\n\r\n").await.unwrap();
        });
        let res = post(
            reqwest::Client::builder().no_proxy().build().unwrap(),
            url,
            &key,
            "id",
            b"{}".to_vec(),
        )
        .await;
        task.await.unwrap();
        assert_eq!(res.unwrap_err().retry_after, 90000);
    }
}
