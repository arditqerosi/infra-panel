use super::*;
use x509_parser::prelude::*;

fn read<T>(pem: &str, look: impl FnOnce(&X509Certificate) -> T) -> T {
    let (_, pem) = parse_x509_pem(pem.as_bytes()).unwrap();
    look(&pem.parse_x509().unwrap())
}

#[test]
fn the_server_certificate_is_signed_by_the_ca_and_only_for_servers() {
    let ca = new_ca().unwrap();
    let server = server(&ca.key).unwrap();
    let (_, ca_pem) = parse_x509_pem(ca.cert.as_bytes()).unwrap();
    let ca_cert = ca_pem.parse_x509().unwrap();
    assert!(ca_cert.is_ca());
    read(&server.cert, |cert| {
        assert_eq!(cert.issuer(), ca_cert.subject());
        assert_eq!(cert.subject().to_string(), "CN=server");
        assert!(!cert.is_ca());
        let usage = cert.extended_key_usage().unwrap().unwrap().value;
        assert!(usage.server_auth && !usage.client_auth);
        let ends = chrono::DateTime::parse_from_rfc3339(&server.ends).unwrap().timestamp();
        assert_eq!(cert.validity().not_after.timestamp(), ends);
        let days = (ends - chrono::Utc::now().timestamp()) / 86400;
        assert!((728..=730).contains(&days), "{days}");
        // The key id of the issuer must be the one that the CA says it has.
        let id_of = |cert: &X509Certificate, issuer: bool| {
            cert.extensions().iter().find_map(|e| match e.parsed_extension() {
                ParsedExtension::SubjectKeyIdentifier(id) if !issuer => Some(id.0.to_vec()),
                ParsedExtension::AuthorityKeyIdentifier(id) if issuer => id.key_identifier.as_ref().map(|id| id.0.to_vec()),
                _ => None,
            })
        };
        assert!(id_of(cert, true).is_some());
        assert_eq!(id_of(cert, true), id_of(&ca_cert, false));
    });
}

#[test]
fn a_device_cannot_pretend_to_be_the_server() {
    let ca = new_ca().unwrap();
    read(&device(&ca.key, "d-1").unwrap().cert, |cert| {
        assert_eq!(cert.subject().to_string(), "CN=d-1");
        let usage = cert.extended_key_usage().unwrap().unwrap().value;
        assert!(usage.client_auth && !usage.server_auth);
    });
}

#[test]
fn a_broken_signing_key_is_named_without_showing_it() {
    let error = server("not a key").err().unwrap();
    assert!(error.contains("signing key") && !error.contains("not a key"));
}

#[test]
fn the_tls_crypt_key_is_2048_random_bits() {
    let key = new_tls_crypt().unwrap();
    let hex: Vec<&str> = key.lines().filter(|line| !line.starts_with('-')).collect();
    assert!(hex.len() == 16 && hex.iter().all(|line| line.len() == 32 && line.chars().all(|c| c.is_ascii_hexdigit())));
    assert_ne!(key, new_tls_crypt().unwrap());
}
