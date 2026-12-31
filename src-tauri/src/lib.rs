mod audit;
mod backup;
mod charts;
mod ci;
mod cluster;
mod cron;
mod dataops;
mod db;
mod deployment;
mod dns;
mod env_files;
mod error;
mod events;
mod expiry;
mod files;
mod git;
mod health;
mod k8s;
mod limits;
mod lock;
mod monitoring;
mod net;
mod notify;
mod pipeline;
mod profile;
mod project;
mod runtime;
mod saved_commands;
mod secrets;
mod server;
mod session;
mod sites;
mod ssh;
mod transfer;
mod tray;
mod tunnel;
mod updates;
mod vpn;

#[cfg(test)]
#[path = "../tests/feature/mod.rs"]
mod live_tests;

use session::{create_pty_session_manager, create_session_manager};
use std::path::PathBuf;
use tauri::Manager;

/// Where the database lives. `DEPLOYMENT_DATA_DIR` points a development run at a scratch folder
/// so it never opens the real one.
pub(crate) fn data_dir(app: &tauri::AppHandle) -> PathBuf {
    match std::env::var("DEPLOYMENT_DATA_DIR") {
        Ok(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => app.path().app_data_dir().expect("Failed to get app data dir"),
    }
}

/// An app opened from Finder gets a bare PATH, without Homebrew's or OrbStack's folders, so deploy
/// steps would not find `docker` or `kubectl`. This takes the PATH of the user's login shell.
#[cfg(all(target_os = "macos", not(debug_assertions)))]
fn use_login_path() {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string());
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let output = std::process::Command::new(shell)
            .args(["-l", "-c", "/usr/bin/printenv PATH"])
            .stdin(std::process::Stdio::null())
            .output();
        let _ = sender.send(output);
    });
    // A shell profile that hangs must not keep the window from opening.
    if let Ok(Ok(output)) = receiver.recv_timeout(std::time::Duration::from_secs(3)) {
        // A profile may print something first: the PATH is the last line.
        let text = String::from_utf8_lossy(&output.stdout);
        if let Some(path) = text.lines().last().filter(|line| output.status.success() && line.contains('/')) {
            std::env::set_var("PATH", path);
        }
    }
}

type Commands = Box<dyn Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync>;

fn commands() -> Commands {
    Box::new(tauri::generate_handler![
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
        server::monitor::server_health,
        server::monitor::set_server_monitored,
        server::history::server_history,
        server::history::disk_forecast,
        server::container_history::container_history,
        limits::get_limits,
        limits::set_limits,
        server::logs::search_logs,
        server::images::image_space,
        server::images::clean_images,
        server::images::scan_images,
        server::security::security_check,
        server::install_updates::plan_updates,
        server::install_updates::install_updates,
        server::install_updates::updates_run,
        server::restart::plan_restart,
        server::restart::restart_server,
        server::restart::restart_run,
        server::sign_ins::list_sign_ins,
        server::ssh_keys::list_sign_in_keys,
        server::ssh_keys::add_sign_in_key,
        server::ssh_keys::delete_sign_in_key,
        server::list_files,
        server::read_text_file,
        server::write_text_file,
        server::download_file,
        server::upload_file,
        server::create_folder,
        server::rename_file,
        server::delete_file,
        project::list_projects,
        project::get_project,
        project::create_project,
        project::update_project,
        project::delete_project,
        project::list_server_projects,
        project::discover_projects,
        project::list_project_env,
        project::set_project_env,
        deployment::list_deployments,
        deployment::trigger_deploy,
        deployment::rollback_deploy,
        deployment::rebuild::rebuild_project,
        deployment::preview_deploy,
        deployment::list_planned_deploys,
        deployment::plan_deploy,
        backup::list_backups,
        backup::backup_now,
        backup::restore_backup,
        backup::delete_backup,
        backup::open_backup_folder,
        backup::cluster::list_cluster_backups,
        backup::cluster::backup_cluster_now,
        backup::cluster::backup_volumes,
        backup::cluster::restore_cluster_backup,
        backup::cluster::delete_cluster_backup,
        backup::cluster::set_cluster_backup_settings,
        backup::state::list_state_copies,
        backup::state::set_state_settings,
        backup::state::copy_state_now,
        backup::state::delete_state_copy,
        backup::state::plan_state_restore,
        backup::state::put_state_copy,
        backup::state::prepare_state_server,
        backup::state::use_state_server,
        saved_commands::list_saved_commands,
        saved_commands::save_command,
        saved_commands::delete_saved_command,
        saved_commands::run_saved_command,
        saved_commands::run_command,
        expiry::list_expiry,
        expiry::add_watched_site,
        expiry::delete_watched_site,
        sites::list_sites,
        cron::list_cronjobs,
        cron::add_cronjob,
        cron::update_cronjob,
        cron::delete_cronjob,
        cron::toggle_cronjob,
        dns::list_dns_providers,
        dns::create_dns_provider,
        dns::update_dns_provider,
        dns::delete_dns_provider,
        dns::list_domains,
        dns::list_dns_records,
        dns::add_dns_record,
        dns::update_dns_record,
        dns::delete_dns_record,
        files::save_text_file,
        transfer::export_settings,
        transfer::import_settings,
        updates::app_version,
        updates::check_update,
        updates::install_update,
        lock::lock_state,
        lock::unlock_app,
        lock::lock_activity,
        lock::lock_app,
        lock::set_app_lock,
        health::cluster_health,
        health::watch::set_cluster_monitored,
        git::list_git_accounts,
        git::add_git_account,
        git::delete_git_account,
        git::list_git_repos,
        git::latest_commit,
        ci::ci_states,
        ci::ci_guard,
        ci::list_ci_runs,
        ci::list_ci_jobs,
        ci::ci_job_log,
        ci::list_ci_workflows,
        ci::start_ci_run,
        ci::rerun_ci_run,
        ci::cancel_ci_run,
        ci::run_ci_job,
        audit::list_audit,
        cluster::list_clusters,
        cluster::get_cluster,
        cluster::save_cluster,
        cluster::delete_cluster,
        cluster::disconnect_cluster,
        cluster::test_cluster,
        cluster::check_cluster_servers,
        cluster::preview_cluster,
        cluster::create_cluster,
        cluster::continue_cluster_setup,
        cluster::stop_cluster_setup,
        cluster::take_back_cluster_setup,
        cluster::unfinished_clusters,
        cluster::check_added_servers,
        cluster::add_cluster_servers,
        cluster::plan_server_removal,
        cluster::remove_cluster_server,
        cluster::gone::plan_gone_server,
        cluster::gone::free_gone_server,
        cluster::gone::take_back_gone_server,
        cluster::gone::remove_gone_server,
        cluster::cluster_setup,
        cluster::list_kube_contexts,
        cluster::cluster_namespaces,
        cluster::cluster_sharing,
        cluster::set_project_limits,
        cluster::project_key,
        cluster::create_project_key,
        cluster::end_project_keys,
        cluster::list_previews,
        cluster::preview_setup,
        cluster::set_up_previews,
        cluster::remove_preview_setup,
        cluster::resolve_preview_domain,
        cluster::plan_preview_dns,
        cluster::add_preview_dns,
        cluster::list_preview_branches,
        cluster::preview_news,
        cluster::plan_preview,
        cluster::create_preview,
        cluster::update_preview,
        cluster::get_preview,
        cluster::preview_step_log,
        cluster::preview_programs,
        cluster::preview_link,
        cluster::check_preview_address,
        cluster::new_preview_password,
        cluster::keep_preview,
        cluster::plan_preview_removal,
        cluster::remove_preview,
        cluster::secret_store_available,
        runtime::runtime_workloads,
        runtime::runtime_metrics,
        runtime::runtime_logs_start,
        runtime::runtime_logs_stop,
        runtime::runtime_shell_start,
        runtime::cluster_terminal_start,
        runtime::shell_write,
        runtime::shell_resize,
        runtime::shell_close,
        runtime::runtime_restart,
        runtime::runtime_scale,
        k8s::watch_cluster,
        k8s::cluster_metrics,
        k8s::delete_pod,
        k8s::rerun_job,
        k8s::suspend_cronjob,
        k8s::cordon_node,
        k8s::plan_drain,
        k8s::drain_node,
        k8s::node_updates,
        k8s::history::cluster_history,
        k8s::list_revisions,
        k8s::go_back_to_revision,
        k8s::search_cluster_logs,
        k8s::pause_autoscaler,
        k8s::resume_autoscaler,
        k8s::get_workload_yaml,
        k8s::replace_workload_yaml,
        k8s::list_volumes,
        k8s::cluster_security,
        k8s::outage::cluster_outage,
        cluster::access::cluster_way_in,
        cluster::access::check_deploy_server,
        cluster::access::change_deploy_server,
        k8s::outage::put_outage_aside,
        cluster::keep_alive::keep_alive_guide,
        k8s::scan_cluster_images,
        k8s::list_secrets,
        k8s::list_configmaps,
        k8s::configmap::get_configmap,
        k8s::configmap::change_configmap,
        k8s::services::list_services,
        k8s::quotas::list_quotas,
        k8s::gitops::gitops_tools,
        k8s::gitops::list_gitops,
        k8s::gitops::guard_object,
        k8s::gitops::guard_package,
        k8s::gitops::managed_packages,
        k8s::gitops::sync_gitops,
        k8s::gitops::pause_gitops,
        env_files::list_env_files,
        env_files::show_env_value,
        env_files::env_value_places,
        env_files::set_env_value,
        k8s::helm::list_helm_releases,
        k8s::helm::get_helm_release,
        k8s::helm::helm_program,
        k8s::helm::install_helm_program,
        k8s::helm::helm_news,
        k8s::helm::note_helm_source,
        k8s::helm::chart_contents,
        k8s::helm::preview_helm_change,
        k8s::helm::preview_helm_rollback,
        k8s::helm::preview_helm_removal,
        k8s::helm::change_helm_package,
        k8s::helm::rollback_helm_package,
        k8s::helm::remove_helm_package,
        k8s::helm::create_password_secret,
        k8s::helm::save_helm_packages,
        k8s::helm::open_helm_packages,
        k8s::helm::close_helm_packages,
        k8s::helm::install_saved_package,
        vpn::list_vpn_gateways,
        vpn::check_vpn_server,
        vpn::install_vpn_gateway,
        vpn::continue_vpn_gateway,
        vpn::renew_vpn_gateway,
        vpn::vpn_run,
        vpn::vpn_gateway_state,
        vpn::change_vpn_ports,
        vpn::start_vpn_gateway,
        vpn::remove_vpn_gateway,
        vpn::list_vpn_devices,
        vpn::add_vpn_device,
        vpn::renew_vpn_device,
        vpn::revoke_vpn_device,
        vpn::vpn_this_computer,
        vpn::open_vpn_program,
        vpn::connect_vpn_here,
        vpn::hand_over_vpn_file,
        vpn::test_vpn_connection,
        vpn::list_vpn_domains,
        vpn::look_at_vpn_domain,
        vpn::look_at_vpn_ingress,
        vpn::vpn_domain_lines,
        vpn::add_vpn_domain,
        vpn::test_vpn_domain,
        vpn::set_vpn_domain_paths,
        vpn::set_vpn_domain_fine_ports,
        vpn::vpn_domain_rule,
        vpn::change_vpn_domain_rule,
        vpn::vpn_domain_dns,
        vpn::change_vpn_domain_dns,
        vpn::forget_vpn_domain,
        charts::list_chart_sources,
        charts::add_chart_source,
        charts::remove_chart_source,
        charts::list_chart_versions,
        k8s::list_network_policies,
        k8s::list_ingresses,
        k8s::list_certificates,
        tunnel::open_tunnel,
        tunnel::list_tunnels,
        tunnel::close_tunnel,
        profile::get_profile,
        pipeline::list_versions,
        pipeline::check_version_images,
        pipeline::set_registry_credentials,
        pipeline::has_registry_credentials,
        pipeline::start_pipeline,
        pipeline::stop_pipeline,
        pipeline::preview::preview_version,
        pipeline::planned::planned_run,
        pipeline::planned::plan_run,
        pipeline::planned::cancel_planned_run,
        pipeline::list_pipeline_runs,
        pipeline::get_pipeline_run,
        pipeline::deploy_lock_status,
        pipeline::force_release_deploy_lock,
        monitoring::prometheus_range,
        monitoring::list_alerts,
        monitoring::silence_alert,
        monitoring::set_errors_token,
        monitoring::has_errors_token,
        monitoring::list_errors,
        dataops::run_data_action,
    ])
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(all(target_os = "macos", not(debug_assertions)))]
    use_login_path();
    let commands = commands();
    let builder = tauri::Builder::default();
    #[cfg(not(target_os = "macos"))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| tray::show_window(app)));
    builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let app_handle = app.handle().clone();
            tauri::async_runtime::block_on(async move {
                let app_data_dir = data_dir(&app_handle);
                let _ = std::fs::create_dir_all(&app_data_dir);
                ssh::known_hosts::init(&app_data_dir);
                let pool = db::init_db(app_data_dir.clone())
                    .await
                    .expect("Failed to initialize database");
                server::service::migrate_credentials(&pool, &app_data_dir.join("deployment.db")).await;
                dns::repository::migrate_credentials(&pool).await;
                if let Err(e) = db::wipe_free_space(&pool).await {
                    eprintln!("The database could not be rewritten: {e}");
                }
                server::service::init(pool.clone());
                vpn::client::clear_files(&app_data_dir);
                if let Err(e) = vpn::repository::stop_unfinished(&pool).await {
                    eprintln!("Unfinished VPN gateways could not be marked: {e}");
                }
                tauri::async_runtime::spawn(backup::schedule::watch(app_handle.clone(), pool.clone()));
                tauri::async_runtime::spawn(backup::cluster::watch(app_handle.clone(), pool.clone()));
                tauri::async_runtime::spawn(backup::state::watch(app_handle.clone(), pool.clone()));
                tauri::async_runtime::spawn(deployment::auto::watch(app_handle.clone(), pool.clone()));
                tauri::async_runtime::spawn(deployment::planned::watch(app_handle.clone(), pool.clone()));
                tauri::async_runtime::spawn(ci::watch::watch(app_handle.clone(), pool.clone()));
                tauri::async_runtime::spawn(sites::watch(app_handle.clone(), pool.clone()));
                tauri::async_runtime::spawn(vpn::devices::watch(app_handle.clone(), pool.clone()));
                let lock = lock::load(&pool).await;
                tauri::async_runtime::spawn(lock::watch(app_handle.clone(), lock.clone()));
                app_handle.manage(lock);
                app_handle.manage(pool);
            });
            app.manage(create_session_manager());
            app.manage(create_pty_session_manager());
            let clusters = cluster::service::SharedClusterManager::default();
            tauri::async_runtime::spawn(vpn::domain::watch::watch(app.handle().clone(), app.state::<db::DbPool>().inner().clone(), clusters.clone()));
            let watches = k8s::watch::SharedWatchManager::default();
            let cluster_monitor = health::watch::SharedClusterMonitor::default();
            app.manage(cluster_monitor.clone());
            tauri::async_runtime::spawn(health::watch::watch(
                app.handle().clone(),
                app.state::<db::DbPool>().inner().clone(),
                clusters.clone(),
                watches.clone(),
                cluster_monitor,
            ));
            tauri::async_runtime::spawn(cluster::previews::watch::watch(app.handle().clone(), app.state::<db::DbPool>().inner().clone(), clusters.clone()));
            let expiry = expiry::SharedExpiry::default();
            tauri::async_runtime::spawn(expiry::watch(
                app.handle().clone(),
                app.state::<db::DbPool>().inner().clone(),
                clusters.clone(),
                watches.clone(),
                expiry.clone(),
            ));
            app.manage(expiry);
            let runs = pipeline::SharedPipelineRegistry::default();
            tauri::async_runtime::spawn(pipeline::planned::watch(
                app.handle().clone(),
                app.state::<db::DbPool>().inner().clone(),
                clusters.clone(),
                runs.clone(),
            ));
            app.manage(runs);
            app.manage(clusters);
            app.manage(watches);
            let monitor = server::monitor::SharedServerMonitor::default();
            app.manage(monitor.clone());
            // Without an icon (a Linux desktop may have no place for one) the window closes as usual.
            if let Err(e) = tray::create(app.handle()) {
                eprintln!("No menu bar icon: {e}");
            }
            tauri::async_runtime::spawn(server::monitor::watch(
                app.handle().clone(),
                app.state::<db::DbPool>().inner().clone(),
                monitor,
            ));
            app.manage(tunnel::SharedTunnelManager::default());
            app.manage(runtime::shell::SharedShellManager::default());
            app.manage(runtime::SharedStreamRegistry::default());
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if tray::hide_window(window) {
                    api.prevent_close();
                }
            }
        })
        .invoke_handler(move |invoke| {
            let refused = invoke.message.webview_ref().try_state::<lock::SharedAppLock>().is_some_and(|lock| lock.refuses(invoke.message.command()));
            if refused {
                invoke.resolver.reject("The app is locked");
                return true;
            }
            commands(invoke)
        })
        .build(tauri::generate_context!())
        .expect("error while running tauri application")
        .run(|_app, _event| {
            if let tauri::RunEvent::Exit = _event {
                vpn::client::clear_files(&data_dir(_app));
            }
            // A click on the app in Finder or the Dock while the window is hidden.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event {
                tray::show_window(_app);
            }
        });
}
