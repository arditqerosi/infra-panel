//! Reads the dates of the certificate a site answers with.

use chrono::{DateTime, Utc};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, Error, SignatureScheme};
use std::sync::Arc;
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use x509_parser::prelude::{FromDer, X509Certificate};

/// Accepts any certificate: an expired one is exactly what this must be able to read. Nothing is
/// sent over the connection, so there is nothing to protect.
#[derive(Debug)]
struct ReadOnly(Arc<CryptoProvider>);

impl ServerCertVerifier for ReadOnly {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

pub fn parse_address(address: &str) -> Result<(String, u16), String> {
    let wrong = || format!("'{}' is not a site address", address.trim());
    let text = address.trim();
    let text = if text.contains("://") { text.to_string() } else { format!("https://{text}") };
    let url = reqwest::Url::parse(&text).map_err(|_| wrong())?;
    if url.scheme() != "https" {
        return Err("Only an https address has a certificate".to_string());
    }
    let host = url.host_str().filter(|h| !h.is_empty()).ok_or_else(wrong)?;
    Ok((host.trim_matches(['[', ']']).to_string(), url.port().unwrap_or(443)))
}

/// The page that is looked at, without what comes after `#`.
pub fn page(address: &str) -> String {
    let text = address.trim();
    let text = if text.contains("://") { text.to_string() } else { format!("https://{text}") };
    reqwest::Url::parse(&text).map_or_else(|_| "/".to_string(), |url| match url.query() {
        Some(query) => format!("{}?{query}", url.path()),
        None => url.path().to_string(),
    })
}

/// From when until when the certificate is valid.
pub async fn validity(host: &str, port: u16) -> Result<(DateTime<Utc>, DateTime<Utc>), String> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(ReadOnly(provider)))
        .with_no_client_auth();
    let name = ServerName::try_from(host.to_string()).map_err(|e| e.to_string())?;
    let tcp = TcpStream::connect((host, port)).await.map_err(|e| e.to_string())?;
    let tls = TlsConnector::from(Arc::new(config))
        .connect(name, tcp)
        .await
        .map_err(|e| format!("No TLS: {e}"))?;
    let certificate = tls
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|chain| chain.first())
        .ok_or("The site sent no certificate")?;
    let (_, certificate) = X509Certificate::from_der(certificate).map_err(|e| e.to_string())?;
    let time = |t: x509_parser::time::ASN1Time| DateTime::from_timestamp(t.timestamp(), 0).ok_or("Not a date");
    Ok((time(certificate.validity().not_before)?, time(certificate.validity().not_after)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_a_person_pastes() {
        for (text, host, port) in [
            ("example.com", "example.com", 443),
            (" example.com:8443 ", "example.com", 8443),
            ("https://Example.com/a?b", "example.com", 443),
            ("10.0.0.1", "10.0.0.1", 443),
            ("[::1]:444", "::1", 444),
        ] {
            assert_eq!(parse_address(text).unwrap(), (host.to_string(), port), "{text}");
        }
        for bad in ["", "http://example.com", "a b"] {
            assert!(parse_address(bad).is_err(), "{bad}");
        }
    }
}
