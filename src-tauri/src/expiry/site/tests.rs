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
