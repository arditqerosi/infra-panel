use super::*;

#[test]
fn accepts_only_safe_addresses() {
    assert_eq!(clean_address(" https://charts.example.com/a/ ").unwrap(), "https://charts.example.com/a");
    assert_eq!(clean_address("https://charts.example.com/index.yaml").unwrap(), "https://charts.example.com");
    assert_eq!(clean_address("oci://ghcr.io/example/shop").unwrap(), "oci://ghcr.io/example/shop");
    assert!(clean_address("http://localhost:8080").is_ok());
    for wrong in ["http://charts.example.com", "https://me:hunter2@charts.example.com", "oci://ghcr.io", "file:///etc", "charts.example.com", "https://charts.example.com/?a=b", ""] {
        let error = clean_address(wrong).unwrap_err();
        assert!(!error.contains("hunter2"), "{wrong}: {error}");
    }
}

#[test]
fn the_sign_in_stays_with_its_source() {
    let of = |url| chart_url("https://charts.example.com/shop", url);
    assert_eq!(of("web-1.0.0.tgz").map(|(url, same)| (url.to_string(), same)).unwrap(), ("https://charts.example.com/shop/web-1.0.0.tgz".to_string(), true));
    assert!(!of("https://files.example.com/web.tgz").unwrap().1);
    assert!(!of("https://charts.example.com:8443/web.tgz").unwrap().1);
    assert!(of("http://charts.example.com/web.tgz").is_err());
    assert!(of("file:///etc/passwd").is_err());
}

#[test]
fn another_file_than_the_listed_one_is_refused() {
    let digest = format!("sha256:{:x}", Sha256::digest(b"chart"));
    assert!(check_digest(b"chart", &digest).is_ok() && check_digest(b"other", &digest).is_err());
}
