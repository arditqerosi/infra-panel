//! Locks the app until the person proves with Touch ID, or the password of the Mac, that it is
//! them. While it is locked no command of the interface is carried out; the background checks and
//! auto-deploy go on.

use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use serde::Serialize;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State};

const CHECK_EVERY: Duration = Duration::from_secs(5);
/// What works while the app is locked.
const ALWAYS: &[&str] = &["lock_state", "unlock_app"];

#[derive(Debug)]
struct Inner {
    /// Lock after this long without a key or a click. `None` = the lock is off.
    minutes: Option<i64>,
    locked: bool,
    active: Instant,
}

#[derive(Debug)]
pub struct AppLock(Mutex<Inner>);

pub type SharedAppLock = Arc<AppLock>;

#[derive(Debug, Serialize)]
pub struct LockState {
    /// This computer can ask who it is.
    pub available: bool,
    pub minutes: Option<i64>,
    pub locked: bool,
}

impl AppLock {
    fn new(minutes: Option<i64>, available: bool) -> Self {
        // Without a password on the Mac nobody could open it again.
        Self(Mutex::new(Inner { minutes, locked: minutes.is_some() && available, active: Instant::now() }))
    }

    fn with<T>(&self, work: impl FnOnce(&mut Inner) -> T) -> T {
        work(&mut self.0.lock().unwrap_or_else(|broken| broken.into_inner()))
    }

    pub fn refuses(&self, command: &str) -> bool {
        !ALWAYS.contains(&command) && self.with(|lock| lock.locked)
    }

    /// True when it was locked by this call.
    fn lock_when_idle(&self, now: Instant) -> bool {
        self.with(|lock| {
            let Some(minutes) = lock.minutes.filter(|_| !lock.locked) else { return false };
            lock.locked = now.duration_since(lock.active) >= Duration::from_secs(minutes as u64 * 60);
            lock.locked
        })
    }
}

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query("CREATE TABLE IF NOT EXISTS app_settings (key TEXT PRIMARY KEY, value TEXT NOT NULL)").execute(pool).await?;
    Ok(())
}

pub async fn load(pool: &DbPool) -> SharedAppLock {
    let saved: Option<String> = sqlx::query_scalar("SELECT value FROM app_settings WHERE key = 'lock_minutes'")
        .fetch_optional(pool)
        .await
        .unwrap_or_default();
    Arc::new(AppLock::new(saved.and_then(|text| text.parse().ok()), person::available()))
}

pub async fn watch(app: AppHandle, lock: SharedAppLock) {
    loop {
        tokio::time::sleep(CHECK_EVERY).await;
        // `Instant` stands still while the Mac sleeps, but the Mac then asks for its own password.
        if person::available() && lock.lock_when_idle(Instant::now()) {
            let _ = app.emit("app-locked", ());
        }
    }
}

async fn ask(reason: &'static str) -> Result<(), String> {
    tokio::task::spawn_blocking(move || person::ask(reason)).await.map_err(map_err)?
}

#[tauri::command]
pub fn lock_state(lock: State<'_, SharedAppLock>) -> LockState {
    let (minutes, locked) = lock.with(|lock| (lock.minutes, lock.locked));
    LockState { available: person::available(), minutes, locked }
}

#[tauri::command]
pub async fn unlock_app(lock: State<'_, SharedAppLock>) -> CmdResult<()> {
    ask("open Deployment").await?;
    lock.with(|lock| {
        lock.locked = false;
        lock.active = Instant::now();
    });
    Ok(())
}

/// A key was pressed or something was clicked.
#[tauri::command]
pub fn lock_activity(lock: State<'_, SharedAppLock>) {
    lock.with(|lock| lock.active = Instant::now());
}

#[tauri::command]
pub fn lock_app(app: AppHandle, lock: State<'_, SharedAppLock>) -> CmdResult<()> {
    if lock.with(|lock| lock.minutes.is_none()) || !person::available() {
        return Err("The lock is off".to_string());
    }
    lock.with(|lock| lock.locked = true);
    app.emit("app-locked", ()).map_err(map_err)
}

/// `None` turns the lock off. Asks first: to know that it works, and that it is the owner.
#[tauri::command]
pub async fn set_app_lock(pool: State<'_, DbPool>, lock: State<'_, SharedAppLock>, minutes: Option<i64>) -> CmdResult<()> {
    if minutes.is_some_and(|minutes| !(1..=24 * 60).contains(&minutes)) {
        return Err("Choose a time between a minute and a day".to_string());
    }
    ask("change the lock of Deployment").await?;
    match minutes {
        Some(minutes) => sqlx::query("INSERT OR REPLACE INTO app_settings (key, value) VALUES ('lock_minutes', ?)").bind(minutes.to_string()),
        None => sqlx::query("DELETE FROM app_settings WHERE key = 'lock_minutes'"),
    }
    .execute(pool.inner())
    .await
    .map_err(map_err)?;
    lock.with(|lock| {
        lock.minutes = minutes;
        lock.active = Instant::now();
    });
    Ok(())
}

#[cfg(target_os = "macos")]
mod person {
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSError, NSString};
    use objc2_local_authentication::{LAContext, LAPolicy};

    /// Touch ID, a watch, or the password of the account.
    const POLICY: LAPolicy = LAPolicy::DeviceOwnerAuthentication;

    pub fn available() -> bool {
        unsafe { LAContext::new().canEvaluatePolicy_error(POLICY) }.is_ok()
    }

    /// Waits for the person, so not on the main thread.
    pub fn ask(reason: &str) -> Result<(), String> {
        let (sender, receiver) = std::sync::mpsc::channel();
        let reply = RcBlock::new(move |ok: Bool, error: *mut NSError| {
            let why = unsafe { error.as_ref() }.map(|e| e.localizedDescription().to_string());
            let _ = sender.send(if ok.as_bool() { Ok(()) } else { Err(why.unwrap_or_default()) });
        });
        let context = unsafe { LAContext::new() };
        unsafe { context.evaluatePolicy_localizedReason_reply(POLICY, &NSString::from_str(reason), &reply) };
        receiver.recv().map_err(|e| e.to_string())?
    }
}

#[cfg(not(target_os = "macos"))]
mod person {
    pub fn available() -> bool {
        false
    }

    pub fn ask(_: &str) -> Result<(), String> {
        Err("The lock only works on a Mac".to_string())
    }
}

#[cfg(test)]
mod tests {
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
}
