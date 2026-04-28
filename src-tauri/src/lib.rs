mod commands;
mod db;
mod models;
mod ssh;

use commands::*;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let app_handle = app.handle().clone();

            tauri::async_runtime::block_on(async move {
                let app_data_dir = app_handle
                    .path()
                    .app_data_dir()
                    .expect("Failed to get app data dir");

                let pool = db::init_db(app_data_dir)
                    .await
                    .expect("Failed to initialize database");

                app_handle.manage(pool);
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_servers,
            get_server,
            create_server,
            delete_server,
            test_server_connection,
            list_projects,
            get_project,
            create_project,
            delete_project,
            list_deployments,
            trigger_deploy,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
