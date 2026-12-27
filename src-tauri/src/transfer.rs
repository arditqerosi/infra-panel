//! Moves the app to another computer: everything a person set up, with its keys and passwords,
//! in one file that is encrypted with a passphrase (the `age` format). What only tells what
//! happened (deploys, audit log, measurements) stays behind.

use crate::cluster::model::Cluster;
use crate::cluster::{repository as clusters, service::kubeconfig_account};
use crate::db::DbPool;
use crate::dns::model::{account as dns_account, DnsProvider};
use crate::dns::repository as dns;
use crate::error::{map_err, CmdResult};
use crate::files::{ask_open_path, ask_save_path};
use crate::git::GitAccount;
use crate::limits::{self, Limits, Owner};
use crate::project::model::Project;
use crate::saved_commands::{self, SavedCommand};
use crate::secrets;
use crate::server::model::Server;
use crate::server::service::{key_account, password_account, stash};
use crate::ssh::known_hosts;
use age::secrecy::SecretString;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use tauri::{AppHandle, State};

/// 2: git accounts have an address. An older app would send such a token to gitlab.com.
const VERSION: u32 = 2;
const MIN_PASSPHRASE: usize = 10;

/// A row and the keychain entries that belong to it, by account name.
#[derive(Serialize, Deserialize)]
struct Item<T> {
    row: T,
    #[serde(default)]
    secrets: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize)]
struct Provider {
    id: String,
    name: String,
    provider: String,
    created_at: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Contents {
    version: u32,
    servers: Vec<Item<Server>>,
    projects: Vec<Item<Project>>,
    clusters: Vec<Item<Cluster>>,
    commands: Vec<SavedCommand>,
    git_accounts: Vec<Item<GitAccount>>,
    dns_providers: Vec<Item<Provider>>,
    /// Host and port.
    sites: Vec<(String, i64)>,
    /// The page of a site that is checked, where it is not the first one: host, port, path.
    pages: Vec<(String, i64, String)>,
    /// By server.
    limits: BTreeMap<String, Limits>,
    /// By cluster.
    cluster_limits: BTreeMap<String, Limits>,
    /// By cluster.
    cluster_backups: BTreeMap<String, crate::backup::cluster::Settings>,
    known_hosts: Vec<String>,
}

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Imported {
    pub added: usize,
    /// Already here, and left as they are.
    pub skipped: usize,
    /// Projects whose auto-deploy was on and is off now.
    pub auto_deploy_off: Vec<String>,
    pub errors: Vec<String>,
}

fn server_accounts(id: &str) -> Vec<String> {
    vec![key_account(id), password_account(id)]
}

fn project_accounts(id: &str) -> Vec<String> {
    vec![crate::project::env::account(id)]
}

fn cluster_accounts(id: &str) -> Vec<String> {
    vec![kubeconfig_account(id), format!("cluster:{id}:registry"), format!("cluster:{id}:errors-token")]
}

fn git_accounts(id: &str) -> Vec<String> {
    vec![crate::git::commands::token_account(id)]
}

/// A refused or failed read stops the export: a file that lacks a key must not look complete.
fn read_secrets(keychain: bool, accounts: &[String]) -> Result<BTreeMap<String, String>, String> {
    let mut found = BTreeMap::new();
    if keychain {
        for account in accounts {
            if let Some(value) = secrets::get_string(account)? {
                found.insert(account.clone(), value);
            }
        }
    }
    Ok(found)
}

async fn all<T>(pool: &DbPool, table: &str) -> Result<Vec<T>, String>
where
    T: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow> + Send + Unpin,
{
    sqlx::query_as::<_, T>(&format!("SELECT * FROM {table}")).fetch_all(pool).await.map_err(map_err)
}

async fn collect(pool: &DbPool, keychain: bool) -> Result<Contents, String> {
    let mut contents = Contents { version: VERSION, known_hosts: known_hosts::lines(), ..Default::default() };
    for row in all::<Server>(pool, "servers").await? {
        let mut secrets = read_secrets(keychain, &server_accounts(&row.id))?;
        // On a machine without a keychain they are in the row, which does not write them out.
        for (account, column) in [(key_account(&row.id), &row.ssh_key_encrypted), (password_account(&row.id), &row.password_encrypted)] {
            if let (Some(bytes), false) = (column, secrets.contains_key(&account)) {
                secrets.insert(account, String::from_utf8(bytes.clone()).map_err(map_err)?);
            }
        }
        contents.servers.push(Item { row, secrets });
    }
    for row in all::<Project>(pool, "projects").await? {
        let secrets = read_secrets(keychain, &project_accounts(&row.id))?;
        contents.projects.push(Item { row, secrets });
    }
    for row in all::<Cluster>(pool, "clusters").await? {
        let secrets = read_secrets(keychain, &cluster_accounts(&row.id))?;
        contents.clusters.push(Item { row, secrets });
    }
    for row in all::<GitAccount>(pool, "git_accounts").await? {
        let secrets = read_secrets(keychain, &git_accounts(&row.id))?;
        contents.git_accounts.push(Item { row, secrets });
    }
    for provider in all::<DnsProvider>(pool, "dns_providers").await? {
        let provider = provider.unlock()?;
        contents.dns_providers.push(Item {
            secrets: BTreeMap::from([(dns_account(&provider.id), provider.credentials_json()?)]),
            row: Provider {
                id: provider.id,
                name: provider.name,
                provider: provider.provider,
                created_at: provider.created_at,
            },
        });
    }
    contents.commands = saved_commands::list(pool, None).await?;
    contents.sites = sqlx::query_as("SELECT host, port FROM watched_sites").fetch_all(pool).await.map_err(map_err)?;
    contents.pages = sqlx::query_as("SELECT host, port, path FROM watched_sites WHERE path <> '/'").fetch_all(pool).await.map_err(map_err)?;
    for Item { row, .. } in &contents.servers {
        let limits = limits::of(pool, Owner::Server, &row.id).await;
        if limits != Limits::default() {
            contents.limits.insert(row.id.clone(), limits);
        }
    }
    for Item { row, .. } in &contents.clusters {
        let limits = limits::of(pool, Owner::Cluster, &row.id).await;
        if limits != Limits::default() {
            contents.cluster_limits.insert(row.id.clone(), limits);
        }
        let backups = crate::backup::cluster::settings(pool, &row.id).await?;
        if backups != Default::default() {
            contents.cluster_backups.insert(row.id.clone(), backups);
        }
    }
    Ok(contents)
}

/// Saves the secrets of a new row. Only the accounts that belong to it: the file must not be able
/// to replace anything else in the keychain.
fn keep_secrets(accounts: &[String], from_file: &BTreeMap<String, String>) -> Result<(), String> {
    for account in accounts {
        if let Some(value) = from_file.get(account) {
            secrets::set(account, value.as_bytes())?;
        }
    }
    Ok(())
}

struct Import<'a> {
    pool: &'a DbPool,
    result: Imported,
}

impl Import<'_> {
    async fn is_here(&mut self, table: &str, id: &str) -> bool {
        let here = sqlx::query_scalar::<_, bool>(&format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE id = ?)"))
            .bind(id)
            .fetch_one(self.pool)
            .await
            .unwrap_or(false);
        if here {
            self.result.skipped += 1;
        }
        here
    }

    /// Counts a row that was written. Without its secrets it would only look usable, so then it
    /// is taken out again.
    async fn finish(&mut self, table: &str, id: &str, name: &str, written: Result<(), String>, accounts: &[String], from_file: &BTreeMap<String, String>) {
        let saved = written.and_then(|()| keep_secrets(accounts, from_file));
        match saved {
            Ok(()) => self.result.added += 1,
            Err(e) => {
                let _ = sqlx::query(&format!("DELETE FROM {table} WHERE id = ?")).bind(id).execute(self.pool).await;
                for account in accounts {
                    let _ = secrets::delete(account);
                }
                self.result.errors.push(format!("{name}: {e}"));
            }
        }
    }
}

async fn insert_server(pool: &DbPool, server: &Server) -> Result<(), String> {
    sqlx::query(
        "INSERT INTO servers (id, name, host, port, username, auth_type, ssh_key_encrypted, password_encrypted, monitored, jump_server_id, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&server.id)
    .bind(&server.name)
    .bind(&server.host)
    .bind(server.port)
    .bind(&server.username)
    .bind(&server.auth_type)
    .bind(&server.ssh_key_encrypted)
    .bind(&server.password_encrypted)
    .bind(server.monitored)
    .bind(&server.jump_server_id)
    .bind(&server.created_at)
    .execute(pool)
    .await
    .map_err(map_err)?;
    Ok(())
}

async fn insert_project(pool: &DbPool, project: &Project) -> Result<(), String> {
    sqlx::query(
        "INSERT INTO projects (id, server_id, name, repo_url, branch, deploy_path, compose_file, pre_deploy, post_deploy, auto_deploy,
            discovered, environment, backup_before_deploy, backup_schedule, backup_hour, backup_copy_to, deployed_by, only_when_ci_passed, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&project.id)
    .bind(&project.server_id)
    .bind(&project.name)
    .bind(&project.repo_url)
    .bind(&project.branch)
    .bind(&project.deploy_path)
    .bind(&project.compose_file)
    .bind(&project.pre_deploy)
    .bind(&project.post_deploy)
    .bind(project.auto_deploy)
    .bind(project.discovered)
    .bind(&project.environment)
    .bind(project.backup_before_deploy)
    .bind(&project.backup_schedule)
    .bind(project.backup_hour)
    .bind(&project.backup_copy_to)
    .bind(&project.deployed_by)
    .bind(project.only_when_ci_passed)
    .bind(&project.created_at)
    .execute(pool)
    .await
    .map_err(map_err)?;
    Ok(())
}

/// Adds what is not here yet. What is here stays as it is.
async fn add(pool: &DbPool, contents: Contents) -> Result<Imported, String> {
    if contents.version > VERSION {
        return Err("The file was made by a newer version of the app. Update this one first.".to_string());
    }
    let mut import = Import { pool, result: Imported::default() };
    for Item { mut row, secrets } in contents.servers {
        if import.is_here("servers", &row.id).await {
            continue;
        }
        // As for a server that is added by hand: without a keychain the database keeps them.
        let stashed = |account: String| secrets.get(&account).and_then(|value| stash(&account, value.as_bytes().to_vec()));
        row.ssh_key_encrypted = stashed(key_account(&row.id));
        row.password_encrypted = stashed(password_account(&row.id));
        let written = insert_server(pool, &row).await;
        import.finish("servers", &row.id, &row.name, written, &[], &secrets).await;
        if let Some(own) = contents.limits.get(&row.id) {
            if let Err(e) = limits::save(pool, Owner::Server, &row.id, own).await {
                import.result.errors.push(format!("{}: {e}", row.name));
            }
        }
    }
    for Item { mut row, secrets } in contents.projects {
        if import.is_here("projects", &row.id).await {
            continue;
        }
        // Two computers must not both deploy the next commit.
        let auto_deploy = std::mem::take(&mut row.auto_deploy);
        let written = insert_project(pool, &row).await;
        let errors = import.result.errors.len();
        import.finish("projects", &row.id, &row.name, written, &project_accounts(&row.id), &secrets).await;
        if auto_deploy && import.result.errors.len() == errors {
            import.result.auto_deploy_off.push(row.name);
        }
    }
    let mut new_clusters = Vec::new();
    for Item { row, secrets } in contents.clusters {
        if import.is_here("clusters", &row.id).await {
            continue;
        }
        let written = clusters::save(pool, &row).await;
        import.finish("clusters", &row.id, &row.name, written, &cluster_accounts(&row.id), &secrets).await;
        new_clusters.push(row.id.clone());
        if let Some(own) = contents.cluster_limits.get(&row.id) {
            if let Err(e) = limits::save(pool, Owner::Cluster, &row.id, own).await {
                import.result.errors.push(format!("{}: {e}", row.name));
            }
        }
    }
    for (id, backups) in &contents.cluster_backups {
        // Only for a cluster that came with this file: another one keeps its own settings.
        if new_clusters.contains(id) {
            if let Err(e) = crate::backup::cluster::save(pool, id, backups).await {
                import.result.errors.push(format!("Backups of a cluster: {e}"));
            }
        }
    }
    for Item { row, secrets } in contents.git_accounts {
        if import.is_here("git_accounts", &row.id).await {
            continue;
        }
        let written = crate::git::commands::insert(pool, &row).await;
        import.finish("git_accounts", &row.id, &row.name, written, &git_accounts(&row.id), &secrets).await;
    }
    for Item { row, secrets } in contents.dns_providers {
        if import.is_here("dns_providers", &row.id).await {
            continue;
        }
        let provider = DnsProvider {
            id: row.id,
            name: row.name,
            provider: row.provider,
            api_key: String::new(),
            api_secret: String::new(),
            created_at: row.created_at,
        };
        let written = dns::insert(pool, &provider).await;
        import.finish("dns_providers", &provider.id, &provider.name, written, &[dns_account(&provider.id)], &secrets).await;
    }
    for command in contents.commands {
        if import.is_here("saved_commands", &command.id).await {
            continue;
        }
        let (id, name) = (command.id.clone(), command.name.clone());
        let written = saved_commands::save(pool, command.into()).await.map(|_| ());
        import.finish("saved_commands", &id, &name, written, &[], &BTreeMap::new()).await;
    }
    for (host, port) in contents.sites {
        let page = contents.pages.iter().find(|(h, p, _)| *h == host && *p == port).map_or("/", |(_, _, path)| path);
        let added = sqlx::query("INSERT OR IGNORE INTO watched_sites (id, host, port, path) VALUES (?, ?, ?, ?)")
            .bind(uuid::Uuid::new_v4().to_string())
            .bind(&host)
            .bind(port)
            .bind(page)
            .execute(pool)
            .await;
        match added {
            Ok(done) if done.rows_affected() > 0 => import.result.added += 1,
            Ok(_) => import.result.skipped += 1,
            Err(e) => import.result.errors.push(format!("{host}: {e}")),
        }
    }
    known_hosts::add_missing(&contents.known_hosts);
    Ok(import.result)
}

fn lock(contents: &Contents, passphrase: String) -> Result<Vec<u8>, String> {
    let text = serde_json::to_vec(contents).map_err(map_err)?;
    age::encrypt(&age::scrypt::Recipient::new(SecretString::from(passphrase)), &text).map_err(map_err)
}

fn unlock(file: &[u8], passphrase: String) -> Result<Contents, String> {
    let text = age::decrypt(&age::scrypt::Identity::new(SecretString::from(passphrase)), file).map_err(|e| match e {
        age::DecryptError::DecryptionFailed | age::DecryptError::KeyDecryptionFailed | age::DecryptError::NoMatchingKeys => {
            "The passphrase is not the one the file was made with".to_string()
        }
        e => format!("Not a file that this app exported: {e}"),
    })?;
    serde_json::from_slice(&text).map_err(|e| format!("Not a file that this app exported: {e}"))
}

/// Returns false when the dialog was closed.
#[tauri::command]
pub async fn export_settings(app: AppHandle, pool: State<'_, DbPool>, passphrase: String) -> CmdResult<bool> {
    if passphrase.chars().count() < MIN_PASSPHRASE {
        return Err(format!("The file holds your keys and passwords: use at least {MIN_PASSPHRASE} characters"));
    }
    let name = format!("deployment-{}.age", chrono::Local::now().format("%Y-%m-%d"));
    let Some(path) = ask_save_path(&app, &name).await? else { return Ok(false) };
    let keychain = tokio::task::spawn_blocking(secrets::available).await.map_err(map_err)?;
    let contents = collect(pool.inner(), keychain).await?;
    // Slow on purpose: that is what makes guessing the passphrase slow.
    let file = tokio::task::spawn_blocking(move || lock(&contents, passphrase)).await.map_err(map_err)??;
    tokio::fs::write(&path, file).await.map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}

/// `None` when the dialog was closed.
#[tauri::command]
pub async fn import_settings(app: AppHandle, pool: State<'_, DbPool>, passphrase: String) -> CmdResult<Option<Imported>> {
    let Some(path) = ask_open_path(&app).await? else { return Ok(None) };
    let file = tokio::fs::read(&path).await.map_err(|e| format!("{}: {e}", path.display()))?;
    let contents = tokio::task::spawn_blocking(move || unlock(&file, passphrase)).await.map_err(map_err)??;
    add(pool.inner(), contents).await.map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uses rows without keychain entries, so it never touches the real keychain.
    #[tokio::test]
    async fn everything_arrives_once_and_nothing_is_replaced() {
        let old = crate::live_tests::pool().await;
        for statement in [
            "INSERT INTO servers (id, name, host, port, username, monitored, created_at) VALUES ('s1', 'bastion', 'b', 22, 'u', 1, 'x')",
            "INSERT INTO servers (id, name, host, port, username, monitored, jump_server_id, created_at) VALUES ('s2', 'inner', '10.0.0.2', 2222, 'u', 0, 's1', 'x')",
            "INSERT INTO projects (id, server_id, name, deploy_path, auto_deploy, backup_schedule, backup_hour, backup_copy_to, deployed_by, only_when_ci_passed, created_at) VALUES ('p', 's2', 'shop', '/srv', 1, 'daily', 4, 's1', 'ci', 1, 'x')",
            "INSERT INTO clusters (id, name, access_kind, server_id, monitored, created_at) VALUES ('c', 'prod', 'ssh_tunnel', 's2', 1, 'x')",
            "INSERT INTO saved_commands (id, server_id, name, command, confirm) VALUES ('k', 's1', 'disk', 'df -h', 1)",
            "INSERT INTO git_accounts (id, provider, name, address, created_at) VALUES ('g', 'gitlab', 'ann', 'https://git.example.com', 'x')",
            "INSERT INTO watched_sites (id, host, port, path) VALUES ('w', 'example.com', 443, '/health')",
            "INSERT INTO server_limits (server_id, cpu, disk) VALUES ('s1', 70, 80)",
            "INSERT INTO cluster_limits (cluster_id, memory) VALUES ('c', 60)",
            "INSERT INTO cluster_backups (cluster_id, schedule, hour, copy_to, before_deploy, since) VALUES ('c', 'weekly', 4, 's1', 1, 'x')",
        ] {
            sqlx::query(statement).execute(&old).await.unwrap();
        }
        let file = lock(&collect(&old, false).await.unwrap(), "a long passphrase".into()).unwrap();
        assert!(!file.windows(7).any(|part| part == b"bastion"));
        assert!(unlock(&file, "another passphrase".into()).is_err_and(|e| e.contains("passphrase")));
        assert!(unlock(b"something else", "a long passphrase".into()).is_err_and(|e| e.contains("Not a file")));

        let new = crate::live_tests::pool().await;
        let result = add(&new, unlock(&file, "a long passphrase".into()).unwrap()).await.unwrap();
        assert_eq!(result, Imported { added: 7, skipped: 0, auto_deploy_off: vec!["shop".into()], errors: vec![] });
        assert_eq!(limits::of(&new, Owner::Cluster, "c").await, Limits { cpu: None, memory: Some(60.0), disk: None });
        let backups = crate::backup::cluster::settings(&new, "c").await.unwrap();
        assert_eq!((backups.schedule.as_deref(), backups.hour, backups.copy_to.as_deref(), backups.before_deploy), (Some("weekly"), 4, Some("s1"), true));
        assert!(all::<Cluster>(&new, "clusters").await.unwrap()[0].monitored);
        assert_eq!(limits::of(&new, Owner::Server, "s1").await, Limits { cpu: Some(70.0), memory: None, disk: Some(80.0) });
        assert_eq!(sqlx::query_scalar::<_, String>("SELECT path FROM watched_sites").fetch_one(&new).await.unwrap(), "/health");
        assert_eq!(all::<GitAccount>(&new, "git_accounts").await.unwrap()[0].address, "https://git.example.com");
        let project = &all::<Project>(&new, "projects").await.unwrap()[0];
        assert!(!project.auto_deploy);
        assert_eq!((project.backup_schedule.as_deref(), project.backup_hour, project.backup_copy_to.as_deref()), (Some("daily"), 4, Some("s1")));
        assert_eq!((project.deployed_by.as_str(), project.only_when_ci_passed), ("ci", true));
        let mut old_file = serde_json::to_value(project).unwrap();
        for field in ["deployed_by", "only_when_ci_passed"] {
            old_file.as_object_mut().unwrap().remove(field);
        }
        let from_old: Project = serde_json::from_value(old_file).unwrap();
        assert_eq!((from_old.deployed_by.as_str(), from_old.only_when_ci_passed), ("app", false));
        let servers = all::<Server>(&new, "servers").await.unwrap();
        assert!(servers.iter().any(|s| s.jump_server_id.as_deref() == Some("s1") && !s.monitored && s.port == 2222));

        sqlx::query("UPDATE servers SET name = 'renamed here' WHERE id = 's1'").execute(&new).await.unwrap();
        let again = add(&new, unlock(&file, "a long passphrase".into()).unwrap()).await.unwrap();
        assert_eq!((again.added, again.skipped), (0, 7));
        assert!(all::<Server>(&new, "servers").await.unwrap().iter().any(|s| s.name == "renamed here"));

        let newer = Contents { version: VERSION + 1, ..Default::default() };
        assert!(add(&new, newer).await.is_err());
    }
}
