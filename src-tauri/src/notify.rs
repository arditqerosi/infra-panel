//! Desktop notifications.

use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

pub fn send(app: &AppHandle, title: &str, body: &str) {
    // A refused permission is the person's choice, not an error to report.
    let _ = app.notification().builder().title(title).body(body).show();
}
