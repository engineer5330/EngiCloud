use super::*;
use rustls::{
    client::{
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        WebPkiServerVerifier,
    },
    pki_types::{CertificateDer, ServerName, UnixTime},
    CertificateError, ClientConfig, DigitallySignedStruct, Error, ProtocolVersion, RootCertStore,
    SignatureScheme,
};
use std::sync::{Arc, OnceLock};
use tokio::net::TcpStream;
use tokio_rustls::{client::TlsStream, TlsConnector};
use x509_parser::{extensions::GeneralName, parse_x509_certificate};

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(super) struct Certificate {
    pub domain: String,
    pub status: String,
    issuer: Option<String>,
    valid_from: Option<i64>,
    pub valid_until: Option<i64>,
    pub days: Option<i64>,
    names: Vec<String>,
    tls: Option<String>,
    pub trusted: Option<bool>,
    pub checked_at: i64,
}
impl Certificate {
    pub fn threshold(&self, cfg: &Config) -> Option<i64> {
        let left = self.valid_until? - self.checked_at;
        cfg.thresholds
            .iter()
            .copied()
            .filter(|d| left <= d * DAY)
            .min()
    }

    fn inspect(&mut self, der: &[u8], cfg: &Config) {
        let Ok((_, cert)) = parse_x509_certificate(der) else {
            return;
        };
        self.issuer = Some(cert.issuer().to_string().chars().take(512).collect());
        self.valid_from = Some(cert.validity().not_before.timestamp() * 1000);
        let until = cert.validity().not_after.timestamp() * 1000;
        self.valid_until = Some(until);
        self.days = Some((until - self.checked_at).div_euclid(DAY));
        if self.trusted == Some(true) && self.threshold(cfg).is_some() {
            self.status = "expiring".into();
        }
        if let Ok(Some(san)) = cert.subject_alternative_name() {
            self.names = san
                .value
                .general_names
                .iter()
                .filter_map(|n| match n {
                    GeneralName::DNSName(name) if name.len() <= 253 => Some(name.to_string()),
                    _ => None,
                })
                .take(128)
                .collect();
        }
    }
}

fn problem(error: &Error) -> &'static str {
    match error {
        Error::InvalidCertificate(
            CertificateError::Expired | CertificateError::ExpiredContext { .. },
        ) => "expired",
        Error::InvalidCertificate(
            CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. },
        ) => "notYetValid",
        Error::InvalidCertificate(
            CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
        ) => "hostnameMismatch",
        Error::InvalidCertificate(_) => "untrusted",
        _ => "tls",
    }
}

// Record the leaf on *failed* handshakes too. Every verification decision,
// including name and signature validation, remains with rustls WebPKI.
#[derive(Debug)]
struct Inspector {
    webpki: Arc<WebPkiServerVerifier>,
    leaf: OnceLock<(Vec<u8>, Option<&'static str>)>,
}
impl ServerCertVerifier for Inspector {
    fn verify_server_cert(
        &self,
        leaf: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        at: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let verified = self.webpki.verify_server_cert(leaf, chain, name, ocsp, at);
        let _ = self
            .leaf
            .set((leaf.to_vec(), verified.as_ref().err().map(problem)));
        verified
    }
    fn verify_tls12_signature(
        &self,
        msg: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.webpki.verify_tls12_signature(msg, cert, dss)
    }
    fn verify_tls13_signature(
        &self,
        msg: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.webpki.verify_tls13_signature(msg, cert, dss)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.webpki.supported_verify_schemes()
    }
}

// Keep the same TLS provider as the outbound HTTP and SMTP clients.
#[expect(
    deprecated,
    reason = "ring is the configured rustls 0.23 provider in Core"
)]
pub(crate) fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

pub(super) async fn handshake(
    stream: TcpStream,
    host: &str,
    cfg: &Config,
    result: &mut Observation,
    roots: RootCertStore,
) -> Result<TlsStream<TcpStream>, &'static str> {
    let name = ServerName::try_from(host.to_owned()).map_err(|_| "tls")?;
    let provider = provider();
    let verifier = Arc::new(Inspector {
        webpki: WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
            .build()
            .map_err(|_| "tls")?,
        leaf: OnceLock::new(),
    });
    let client = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| "tls")?
        .dangerous()
        .with_custom_certificate_verifier(verifier.clone())
        .with_no_client_auth();
    let session = TlsConnector::from(Arc::new(client))
        .connect(name, stream)
        .await;
    let error = verifier.leaf.get().and_then(|(_, e)| *e).unwrap_or("tls");
    let mut info = Certificate {
        domain: host.into(),
        checked_at: now(),
        status: if session.is_ok() { "valid" } else { error }.into(),
        tls: session
            .as_ref()
            .ok()
            .and_then(|s| match s.get_ref().1.protocol_version()? {
                ProtocolVersion::TLSv1_2 => Some("TLS 1.2".into()),
                ProtocolVersion::TLSv1_3 => Some("TLS 1.3".into()),
                _ => None,
            }),
        trusted: verifier.leaf.get().map(|_| session.is_ok()),
        ..Default::default()
    };
    if let Some((der, _)) = verifier.leaf.get() {
        info.inspect(der, cfg);
    }
    if result.certificate.is_none() {
        result.certificate = Some(info);
    }
    session.map_err(|_| error)
}
