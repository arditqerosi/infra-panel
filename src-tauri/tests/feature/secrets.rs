use super::*;

/// Writes to the real keychain, under a service name of its own.
#[test]
#[ignore]
fn live_48_the_keychain_keeps_all_secrets_in_one_entry() {
    assert!(std::env::var("DEPLOYMENT_KEYCHAIN_SERVICE").is_ok_and(|s| s.starts_with("deployment-test")));
    let long = vec![b'k'; 20_000];
    Keychain.write("old", b"from before").unwrap();
    let mut store = Store::new(Keychain, true);
    assert_eq!(store.get("old").unwrap().unwrap(), b"from before");
    store.set("long", &long).unwrap();
    let mut next = Store::new(Keychain, true);
    assert_eq!(next.get("old").unwrap().unwrap(), b"from before");
    assert_eq!(Keychain.read("old").unwrap(), None);
    assert_eq!(next.get("long").unwrap().unwrap(), long);
    assert!(available());
    Keychain.remove(SHARED).unwrap();
    assert_eq!(Keychain.read(SHARED).unwrap(), None);
}

/// An entry that another program made stands for one of an older build. With questions
/// switched off, anything that would ask fails instead.
#[cfg(target_os = "macos")]
#[test]
#[ignore]
fn live_74_entries_of_another_build_are_changed_and_deleted_without_a_question() {
    assert!(std::env::var("DEPLOYMENT_KEYCHAIN_SERVICE").is_ok_and(|s| s.starts_with("deployment-test")));
    let _quiet = security_framework::os::macos::keychain::SecKeychain::disable_user_interaction().unwrap();
    let made = std::process::Command::new("security")
        .args(["add-generic-password", "-s", &service(), "-a", "foreign", "-w", "fake"])
        .status()
        .unwrap();
    assert!(made.success());
    assert!(Keychain.read("foreign").is_err(), "reading it would ask");
    Keychain.write("foreign", b"new").unwrap();
    Keychain.remove("foreign").unwrap();
    assert_eq!(Keychain.read("foreign").unwrap(), None);
}
