//! Certificates of a VPN. The key that signs them never leaves this computer.

use crate::error::map_err;
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, KeyUsagePurpose, PKCS_ECDSA_P256_SHA256,
};
use time::{Duration, OffsetDateTime};

const CA_NAME: &str = "Deployment VPN CA";
const CA_DAYS: i64 = 3650;
const SERVER_DAYS: i64 = 730;
const DEVICE_DAYS: i64 = 365;

/// A certificate and its private key, both as PEM.
pub struct Signed {
    pub cert: String,
    pub key: String,
    /// RFC 3339
    pub ends: String,
}

fn params(name: &str, days: i64) -> Result<(CertificateParams, String), String> {
    let mut params = CertificateParams::new(Vec::<String>::new()).map_err(map_err)?;
    let now = OffsetDateTime::now_utc();
    let ends = now + Duration::days(days);
    params.distinguished_name = DistinguishedName::new();
    params.distinguished_name.push(DnType::CommonName, name);
    // The clock of a device may be behind.
    params.not_before = now - Duration::days(1);
    params.not_after = ends;
    let ends = chrono::DateTime::from_timestamp(ends.unix_timestamp(), 0).ok_or("The end date is out of range")?;
    Ok((params, ends.to_rfc3339()))
}

fn ca_params() -> Result<(CertificateParams, String), String> {
    let (mut params, ends) = params(CA_NAME, CA_DAYS)?;
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    Ok((params, ends))
}

pub fn new_ca() -> Result<Signed, String> {
    let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).map_err(map_err)?;
    let (params, ends) = ca_params()?;
    let cert = params.self_signed(&key).map_err(map_err)?.pem();
    Ok(Signed { cert, key: key.serialize_pem(), ends })
}

fn sign(ca_key: &str, name: &str, purpose: ExtendedKeyUsagePurpose, days: i64) -> Result<Signed, String> {
    let ca_key = KeyPair::from_pem(ca_key).map_err(|_| "The signing key in the keychain cannot be read".to_string())?;
    // Only the name and the key of the CA end up in what it signs, and both are always the same.
    let issuer = Issuer::new(ca_params()?.0, ca_key);
    let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).map_err(map_err)?;
    let (mut params, ends) = params(name, days)?;
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![purpose];
    params.use_authority_key_identifier_extension = true;
    let cert = params.signed_by(&key, &issuer).map_err(map_err)?.pem();
    Ok(Signed { cert, key: key.serialize_pem(), ends })
}

pub fn server(ca_key: &str) -> Result<Signed, String> {
    sign(ca_key, "server", ExtendedKeyUsagePurpose::ServerAuth, SERVER_DAYS)
}

/// `id` is the name by which the gateway knows the device.
pub fn device(ca_key: &str, id: &str) -> Result<Signed, String> {
    sign(ca_key, id, ExtendedKeyUsagePurpose::ClientAuth, DEVICE_DAYS)
}

/// The key that hides the VPN from everybody who does not have it (`tls-crypt`).
pub fn new_tls_crypt() -> Result<String, String> {
    let mut random = [0u8; 256];
    rustls::crypto::ring::default_provider().secure_random.fill(&mut random).map_err(|_| "This computer gave no random numbers".to_string())?;
    let lines: String = random.chunks(16).map(|line| line.iter().map(|byte| format!("{byte:02x}")).collect::<String>() + "\n").collect();
    Ok(format!("-----BEGIN OpenVPN Static key V1-----\n{lines}-----END OpenVPN Static key V1-----\n"))
}

#[cfg(test)]
#[path = "../../tests/unit/vpn/pki.rs"]
mod tests;
