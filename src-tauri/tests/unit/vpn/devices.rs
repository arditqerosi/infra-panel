use super::*;
use crate::vpn::model::tests::gateway;

#[test]
fn the_first_free_address() {
    let range = Net::parse("10.8.0.0/24").unwrap();
    let used = |numbers: std::ops::RangeInclusive<u8>| numbers.map(|n| format!("10.8.0.{n}")).collect::<Vec<_>>();
    assert_eq!(free_address(&range, &[]).unwrap().to_string(), "10.8.0.2");
    assert_eq!(free_address(&range, &used(2..=9)).unwrap().to_string(), "10.8.0.10");
    assert_eq!(free_address(&range, &used(2..=252)).unwrap().to_string(), "10.8.0.253");
    assert_eq!(free_address(&range, &used(2..=253)), None);
}

#[test]
fn names() {
    assert_eq!(read_name("  Mira, phone ").unwrap(), "Mira, phone");
    assert!(read_name("  ").is_err() && read_name(&"x".repeat(61)).is_err());
    assert_eq!(file_name(&gateway(), "Mira/../phone"), "web-01-Mira----phone.ovpn");
}
