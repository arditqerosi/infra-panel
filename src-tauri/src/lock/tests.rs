use super::*;

#[test]
fn only_unlocking_works_while_it_is_locked() {
    let lock = AppLock::new(Some(5), true);
    assert!(lock.refuses("trigger_deploy") && lock.refuses("lock_activity") && lock.refuses("set_app_lock"));
    assert!(!lock.refuses("unlock_app") && !lock.refuses("lock_state"));
    // Off, or no way to open it again.
    assert!(!AppLock::new(None, true).refuses("trigger_deploy"));
    assert!(!AppLock::new(Some(5), false).refuses("trigger_deploy"));
}

#[test]
fn it_locks_after_the_chosen_time() {
    let lock = AppLock::new(Some(5), true);
    lock.with(|lock| lock.locked = false);
    let start = lock.with(|lock| lock.active);
    assert!(!lock.lock_when_idle(start + Duration::from_secs(299)));
    assert!(lock.lock_when_idle(start + Duration::from_secs(300)));
    assert!(lock.refuses("list_servers"));
    assert!(!lock.lock_when_idle(start + Duration::from_secs(400)));
}
