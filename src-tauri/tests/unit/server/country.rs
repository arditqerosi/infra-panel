use super::*;

#[test]
fn finds_the_country_of_an_address() {
    // Two that do not move: Google's name server and RIPE's own network.
    for (address, country) in [
        ("8.8.8.8", "US"),
        ("::ffff:8.8.8.8", "US"),
        ("193.0.6.139", "NL"),
        ("2001:67c:2e8:22::c100:68b", "NL"),
    ] {
        assert_eq!(of(address).as_deref(), Some(country), "{address}");
    }
}

#[test]
fn says_nothing_about_what_has_no_country() {
    for address in ["0.0.0.0", "10.0.0.4", "192.168.1.2", "127.0.0.1", "255.255.255.255", "::1", "fe80::1", "fd00::1", "web-1.example.com", ""] {
        assert_eq!(of(address), None, "{address}");
    }
}

#[test]
fn a_range_starts_at_its_first_address_and_ends_before_the_next() {
    let mut data: &[u8] = &[0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 9, 0, 0, 1, 0, b'Z', b'Z', b'A', b'L', b'D', b'E'];
    let ranges = Ranges::read(&mut data, 4).unwrap();
    assert!(data.is_empty());
    assert_eq!([8, 9, 255, 256, 9999].map(|at| ranges.at(at)), [None, Some("AL"), Some("AL"), Some("DE"), Some("DE")]);
}
