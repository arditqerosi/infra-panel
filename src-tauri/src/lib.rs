mod commands;
mod db;
mod models;
mod session;
mod ssh;

use commands::*;
use session::{create_pty_session_manager, create_session_manager};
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

            // Initialize session managers
            app.manage(create_session_manager());
            app.manage(create_pty_session_manager());

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_servers,
            get_server,
            create_server,
            update_server,
            delete_server,
            test_server_connection,
            connect_server,
            disconnect_server,
            execute_command,
            list_projects,
            get_project,
            create_project,
            update_project,
            delete_project,
            list_server_projects,
            discover_projects,
            list_deployments,
            trigger_deploy,
            start_pty,
            write_pty,
            resize_pty,
            close_pty,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
