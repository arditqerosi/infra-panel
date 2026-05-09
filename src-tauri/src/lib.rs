mod cron;
mod db;
mod deployment;
mod dns;
mod error;
mod project;
mod server;
mod session;
mod ssh;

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
            app.manage(create_session_manager());
            app.manage(create_pty_session_manager());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            server::list_servers,
            server::get_server,
            server::create_server,
            server::update_server,
            server::delete_server,
            server::test_server_connection,
            server::connect_server,
            server::disconnect_server,
            server::execute_command,
            server::start_pty,
            server::write_pty,
            server::resize_pty,
            server::close_pty,
            project::list_projects,
            project::get_project,
            project::create_project,
            project::update_project,
            project::delete_project,
            project::list_server_projects,
            project::discover_projects,
            deployment::list_deployments,
            deployment::trigger_deploy,
            cron::list_cronjobs,
            cron::add_cronjob,
            cron::update_cronjob,
            cron::delete_cronjob,
            cron::toggle_cronjob,
            dns::list_dns_providers,
            dns::create_dns_provider,
            dns::delete_dns_provider,
            dns::list_domains,
            dns::list_dns_records,
            dns::add_dns_record,
            dns::update_dns_record,
            dns::delete_dns_record,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
