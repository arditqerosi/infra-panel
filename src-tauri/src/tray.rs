//! The icon in the menu bar. Closing the window hides it, so the checks, the notifications and
//! auto-deploy go on; quitting is a choice of its own.

use crate::db::DbPool;
use crate::health::watch::SharedClusterMonitor;
use crate::notify;
use crate::server::monitor::SharedServerMonitor;
use std::sync::Mutex;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, Window};

const TRAY: &str = "main";
const WINDOW: &str = "main";
/// Menu ids that open a screen are this and its path.
const GO: &str = "go:";
const MAX_PROBLEMS: usize = 8;

/// What the menu shows now, so that an open menu is only replaced when something changed.
#[derive(Default)]
struct Shown(Mutex<Vec<(String, String)>>);

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    app.manage(Shown::default());
    let builder = TrayIconBuilder::with_id(TRAY)
        .tooltip("Deployment")
        .menu(&menu(app, &[])?)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "quit" => app.exit(0),
            "open" => show_window(app),
            id => {
                if let Some(path) = id.strip_prefix(GO) {
                    show_window(app);
                    let _ = app.emit("go-to", path);
                }
            }
        });
    // macOS colours a template image itself, for a light and a dark menu bar.
    #[cfg(target_os = "macos")]
    let builder = builder.icon(TEMPLATE_ICON).icon_as_template(true);
    #[cfg(not(target_os = "macos"))]
    let builder = match app.default_window_icon() {
        Some(icon) => builder.icon(icon.clone()),
        None => builder.icon(TEMPLATE_ICON),
    };
    builder.build(app)?;
    Ok(())
}

const TEMPLATE_ICON: Image<'_> = tauri::include_image!("icons/tray.png");

/// `rows`: menu id and text; an empty id is a heading.
fn menu(app: &AppHandle, rows: &[(String, String)]) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::new(app)?;
    for (index, (id, text)) in rows.iter().enumerate() {
        if id.is_empty() {
            if index > 0 {
                menu.append(&PredefinedMenuItem::separator(app)?)?;
            }
            menu.append(&MenuItem::new(app, text, false, None::<&str>)?)?;
        } else {
            menu.append(&MenuItem::with_id(app, id, text, true, None::<&str>)?)?;
        }
    }
    if !rows.is_empty() {
        menu.append(&PredefinedMenuItem::separator(app)?)?;
    }
    menu.append(&MenuItem::with_id(app, "open", "Open Deployment", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?)?;
    Ok(menu)
}

#[derive(sqlx::FromRow)]
struct RecentDeploy {
    name: String,
    status: String,
    at: String,
    path: String,
}

pub(crate) async fn recent_deploys(pool: &DbPool) -> Result<Vec<(String, String)>, sqlx::Error> {
    let recent = sqlx::query_as::<_, RecentDeploy>(
        "SELECT p.name AS name, d.status AS status, d.started_at AS at, '/servers/' || p.server_id AS path
           FROM deployments d JOIN projects p ON p.id = d.project_id
         UNION ALL
         SELECT c.name || ' ' || substr(r.version, 1, 12), r.status, r.started_at, '/clusters/' || c.id || '/deploy'
           FROM pipeline_runs r JOIN clusters c ON c.id = r.cluster_id
         ORDER BY at DESC LIMIT 5",
    )
    .fetch_all(pool)
    .await?;
    Ok(recent
        .into_iter()
        .map(|deploy| {
            let at = chrono::DateTime::parse_from_rfc3339(&deploy.at)
                .map(|at| at.with_timezone(&chrono::Local).format("%d %b %H:%M").to_string())
                .unwrap_or_default();
            (format!("{GO}{}", deploy.path), format!("{}: {}, {at}", deploy.name, deploy.status))
        })
        .collect())
}

fn all_fine(servers: usize, clusters: usize) -> String {
    let watched: Vec<String> = [(servers, "server"), (clusters, "cluster")]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, what)| format!("{count} {what}{}", if count == 1 { "" } else { "s" }))
        .collect();
    if watched.is_empty() {
        return "Nothing is watched".to_string();
    }
    format!("{}, no problems", watched.join(", "))
}

/// Brings the menu up to date with the servers, the clusters and the deploys.
pub async fn refresh(app: &AppHandle) {
    let (Some(shown), Some(tray)) = (app.try_state::<Shown>(), app.tray_by_id(TRAY)) else { return };
    let (Some(pool), Some(monitor)) = (app.try_state::<DbPool>(), app.try_state::<SharedServerMonitor>()) else {
        return;
    };
    let names: Vec<(String, String)> = sqlx::query_as("SELECT id, name FROM servers ORDER BY name")
        .fetch_all(pool.inner())
        .await
        .unwrap_or_default();
    let cluster_names: Vec<(String, String)> = sqlx::query_as("SELECT id, name FROM clusters ORDER BY name")
        .fetch_all(pool.inner())
        .await
        .unwrap_or_default();
    let health = monitor.health().await;
    let clusters = match app.try_state::<SharedClusterMonitor>() {
        Some(monitor) => monitor.problems().await,
        None => Default::default(),
    };
    let in_clusters = cluster_names.iter().flat_map(|(id, name)| {
        let texts = clusters.get(id).into_iter().flatten();
        texts.map(move |text| (format!("{GO}/clusters/{id}"), format!("{name}: {text}")))
    });
    let problems: Vec<(String, String)> = names
        .iter()
        .filter_map(|(id, name)| Some((id, name, health.get(id)?)))
        .flat_map(|(id, name, health)| {
            health.problems.iter().map(move |text| (format!("{GO}/servers/{id}"), format!("{name}: {text}")))
        })
        .chain(in_clusters)
        .collect();

    let mut rows = Vec::new();
    let heading = |text: String| (String::new(), text);
    if problems.is_empty() {
        rows.push(heading(all_fine(health.len(), clusters.len())));
    } else {
        rows.push(heading(format!("Problems ({})", problems.len())));
        rows.extend(problems.iter().take(MAX_PROBLEMS).cloned());
    }
    let recent = recent_deploys(pool.inner()).await.unwrap_or_default();
    if !recent.is_empty() {
        rows.push(heading("Recent deploys".to_string()));
        rows.extend(recent);
    }

    {
        let Ok(mut shown) = shown.0.lock() else { return };
        if *shown == rows {
            return;
        }
        shown.clone_from(&rows);
    }
    if let Ok(menu) = menu(app, &rows) {
        let _ = tray.set_menu(Some(menu));
    }
    // Beside the icon, so a problem is seen without opening the menu.
    let count = (!problems.is_empty()).then(|| problems.len().to_string());
    let _ = tray.set_title(count);
}

pub fn show_window(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Hides the window instead of closing it. False when there is no icon to bring it back with.
pub fn hide_window(window: &Window) -> bool {
    let app = window.app_handle().clone();
    if app.tray_by_id(TRAY).is_none() {
        return false;
    }
    let window = window.clone();
    tauri::async_runtime::spawn(async move {
        // macOS leaves a black screen behind when a full-screen window is hidden.
        if window.is_fullscreen().unwrap_or(false) {
            let _ = window.set_fullscreen(false);
            tokio::time::sleep(std::time::Duration::from_millis(900)).await;
        }
        let _ = window.hide();
        #[cfg(target_os = "macos")]
        let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
        tell_once(&app);
    });
    true
}

/// The first time only: a closed window that keeps working should not be a surprise.
fn tell_once(app: &AppHandle) {
    let marker = crate::data_dir(app).join("told-about-tray");
    if !marker.exists() && std::fs::write(&marker, "").is_ok() {
        notify::send(
            app,
            "Deployment is still running",
            "It keeps watching your servers and clusters. Open or quit it from its icon in the menu bar.",
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_heading_counts_what_is_watched() {
        assert_eq!(all_fine(0, 0), "Nothing is watched");
        assert_eq!(all_fine(1, 0), "1 server, no problems");
        assert_eq!(all_fine(2, 1), "2 servers, 1 cluster, no problems");
    }

    #[tokio::test]
    async fn recent_deploys_of_projects_and_clusters_are_mixed_by_time() {
        let pool = crate::live_tests::pool().await;
        crate::pipeline::repository::migrate(&pool).await.unwrap();
        for statement in [
            "INSERT INTO servers (id, name, host, username, created_at) VALUES ('s', 'web', 'h', 'u', '')",
            "INSERT INTO projects (id, server_id, name, deploy_path, created_at) VALUES ('p', 's', 'shop', '/srv', '')",
            "INSERT INTO clusters (id, name, access_kind, created_at) VALUES ('c', 'prod', 'kubeconfig', '')",
            "INSERT INTO deployments (id, project_id, status, started_at) VALUES ('1', 'p', 'success', '2026-01-01T10:00:00+00:00'), ('2', 'p', 'failed', '2026-01-03T10:00:00+00:00')",
            "INSERT INTO pipeline_runs (id, cluster_id, version, kind, status, started_at) VALUES ('3', 'c', 'abcdefabcdefabcdef', 'deploy', 'success', '2026-01-02T10:00:00+00:00')",
        ] {
            sqlx::query(statement).execute(&pool).await.unwrap();
        }
        let rows = recent_deploys(&pool).await.unwrap();
        let ids: Vec<&str> = rows.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, vec!["go:/servers/s", "go:/clusters/c/deploy", "go:/servers/s"]);
        assert!(rows[0].1.starts_with("shop: failed, 03 Jan"), "{}", rows[0].1);
        assert!(rows[1].1.starts_with("prod abcdefabcdef: success"), "{}", rows[1].1);
    }
}
