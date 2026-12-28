use super::*;
use std::cell::{Cell, RefCell};

/// What every other test gets in place of the keychain.
#[derive(Default)]
pub(super) struct Memory(RefCell<BTreeMap<String, Vec<u8>>>);

impl Entries for Memory {
    fn read(&self, account: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(self.0.borrow().get(account).cloned())
    }
    fn write(&self, account: &str, value: &[u8]) -> Result<(), String> {
        self.0.borrow_mut().insert(account.into(), value.to_vec());
        Ok(())
    }
    fn remove(&self, account: &str) -> Result<(), String> {
        self.0.borrow_mut().remove(account);
        Ok(())
    }
}

#[test]
fn tests_never_reach_the_real_keychain() {
    let _in_memory: MutexGuard<'static, Store<Memory>> = store().unwrap();
    assert!(service().starts_with("deployment-test"));
}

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
