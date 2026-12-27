use super::*;
use std::cell::{Cell, RefCell};

/// Counts reads of existing entries: each could be a question to the person.
#[derive(Default)]
struct Fake {
    kept: RefCell<BTreeMap<String, Vec<u8>>>,
    questions: Cell<usize>,
    refuse: Cell<bool>,
    refuse_writes: Cell<bool>,
}

impl Entries for &Fake {
    fn read(&self, account: &str) -> Result<Option<Vec<u8>>, String> {
        let value = self.kept.borrow().get(account).cloned();
        if value.is_some() {
            self.questions.set(self.questions.get() + 1);
            if self.refuse.get() {
                return Err("refused".into());
            }
        }
        Ok(value)
    }
    fn write(&self, account: &str, value: &[u8]) -> Result<(), String> {
        if self.refuse_writes.get() {
            return Err("refused".into());
        }
        self.kept.borrow_mut().insert(account.into(), value.to_vec());
        Ok(())
    }
    fn remove(&self, account: &str) -> Result<(), String> {
        self.kept.borrow_mut().remove(account);
        Ok(())
    }
}

impl Fake {
    fn names(&self) -> Vec<String> {
        self.kept.borrow().keys().cloned().collect()
    }
    fn old() -> Self {
        let fake = Fake::default();
        for name in ["a", "b", "c"] {
            (&fake).write(name, name.as_bytes()).unwrap();
        }
        fake
    }
}

#[test]
fn old_entries_move_into_one_and_then_there_is_one_question() {
    let fake = Fake::old();
    let mut first = Store::new(&fake, true);
    for name in ["a", "b", "c"] {
        assert_eq!(first.get(name).unwrap().unwrap(), name.as_bytes());
    }
    assert_eq!(fake.questions.get(), 3);
    assert_eq!(fake.names(), ["a", SHARED, "b", "c"]);

    fake.questions.set(0);
    let mut next = Store::new(&fake, true);
    for name in ["a", "b", "c", "a"] {
        assert_eq!(next.get(name).unwrap().unwrap(), name.as_bytes());
    }
    assert_eq!(next.get("none").unwrap(), None);
    assert_eq!(fake.questions.get(), 1);
    assert_eq!(fake.names(), [SHARED]);
}

#[test]
fn a_refused_or_damaged_shared_entry_is_never_replaced() {
    let fake = Fake::default();
    Store::new(&fake, true).set("a", b"1").unwrap();
    let before = fake.kept.borrow().clone();
    fake.refuse.set(true);
    let mut store = Store::new(&fake, true);
    assert!(store.get("a").is_err() && store.set("b", b"2").is_err() && store.delete("a").is_err());
    assert_eq!(*fake.kept.borrow(), before);
    fake.refuse.set(false);
    assert_eq!(store.get("a").unwrap().unwrap(), b"1");

    (&fake).write(SHARED, b"not json").unwrap();
    assert!(Store::new(&fake, true).set("b", b"2").is_err());
    assert_eq!(fake.kept.borrow()[SHARED], b"not json");
}

#[test]
fn an_old_entry_stays_when_the_shared_one_cannot_be_written() {
    let fake = Fake::old();
    fake.refuse_writes.set(true);
    let mut store = Store::new(&fake, true);
    assert_eq!(store.get("a").unwrap().unwrap(), b"a");
    assert!(store.set("b", b"new").is_err());
    assert_eq!(fake.names(), ["a", "b", "c"]);
}

#[test]
fn new_values_replace_old_entries_and_deleted_ones_stay_gone() {
    let fake = Fake::old();
    let mut store = Store::new(&fake, true);
    store.set("a", b"new").unwrap();
    store.get("b").unwrap();
    store.delete("b").unwrap();
    store.delete("c").unwrap();
    assert_eq!(fake.names(), [SHARED]);
    let mut next = Store::new(&fake, true);
    assert_eq!(next.get("a").unwrap().unwrap(), b"new");
    assert_eq!((next.get("b").unwrap(), next.get("c").unwrap()), (None, None));
}

#[test]
fn elsewhere_each_secret_keeps_its_own_entry() {
    let fake = Fake::old();
    let mut store = Store::new(&fake, false);
    store.set("d", b"d").unwrap();
    store.get("a").unwrap();
    store.delete("b").unwrap();
    assert_eq!(fake.names(), ["a", "c", "d"]);
}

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
