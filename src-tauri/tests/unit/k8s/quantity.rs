use super::*;

#[test]
fn reads_cpu() {
    assert_eq!(cpu_millis("250m"), Some(250));
    assert_eq!(cpu_millis("1"), Some(1000));
    assert_eq!(cpu_millis("0.5"), Some(500));
    assert_eq!(cpu_millis("624143551n"), Some(624));
    assert_eq!(cpu_millis("1500u"), Some(2));
    assert_eq!(cpu_millis("abc"), None);
}

#[test]
fn reads_memory() {
    assert_eq!(bytes("128Mi"), Some(134217728));
    assert_eq!(bytes("1Gi"), Some(1073741824));
    assert_eq!(bytes("429388Ki"), Some(439693312));
    assert_eq!(bytes("2G"), Some(2000000000));
    assert_eq!(bytes("1000"), Some(1000));
    assert_eq!(bytes("1e3"), Some(1000));
    assert_eq!(bytes("x"), None);
}
