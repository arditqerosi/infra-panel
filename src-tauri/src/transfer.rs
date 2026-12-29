//! Moves the app to another computer: everything a person set up, with its keys and passwords,
//! in one file that is encrypted with a passphrase (the `age` format). What only tells what
//! happened (deploys, audit log, measurements) stays behind.

use crate::backup::state;
use crate::charts;
use crate::cluster::model::Cluster;
use crate::cluster::setup::{repository as setups, token_account};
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
use crate::vpn::domain as vpn_domains;
use crate::vpn::gateway::install::{ca_account, tls_crypt_account};
use crate::vpn::model::{Device, Gateway, GatewayStatus};
use crate::vpn::repository as vpn;
use age::secrecy::SecretString;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use tauri::{AppHandle, State};

/// 2: git accounts have an address. An older app would send such a token to gitlab.com.
/// 3: VPN gateways. An older app would leave out their signing keys without a word.
const VERSION: u32 = 3;
const VERSION_WITHOUT_VPN: u32 = 2;
pub(crate) const MIN_PASSPHRASE: usize = 10;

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

/// Where Helm charts come from. What it offers is asked again on the other computer.
#[derive(Serialize, Deserialize)]
struct Source {
    id: String,
    address: String,
    username: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct VpnGateway {
    gateway: Gateway,
    /// It is not in `gateway`, which also goes to the window.
    ca_cert: String,
    devices: Vec<Device>,
    domains: Vec<vpn_domains::Domain>,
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
    chart_sources: Vec<Item<Source>>,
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
    /// How the state of a cluster is copied, by cluster.
    cluster_states: BTreeMap<String, state::Settings>,
    /// Which servers the clusters made by the app consist of. One that is not finished stays behind.
    cluster_setups: Vec<setups::ClusterSetup>,
    vpn_gateways: Vec<Item<VpnGateway>>,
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
    vec![kubeconfig_account(id), token_account(id), state::key_account(id), format!("cluster:{id}:registry"), format!("cluster:{id}:errors-token")]
}

fn git_accounts(id: &str) -> Vec<String> {
    vec![crate::git::commands::token_account(id)]
}

fn vpn_accounts(id: &str) -> Vec<String> {
    vec![ca_account(id), tls_crypt_account(id)]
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
    let mut contents = Contents { version: VERSION_WITHOUT_VPN, known_hosts: known_hosts::lines(), ..Default::default() };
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
    for source in charts::repository::list(pool).await? {
        let secrets = read_secrets(keychain, &[charts::service::account(&source.id)])?;
        contents.chart_sources.push(Item { row: Source { id: source.id, address: source.address, username: source.username }, secrets });
    }
    let domains = vpn_domains::repository::list(pool).await?;
    for gateway in vpn::list(pool).await? {
        if matches!(gateway.status, GatewayStatus::Installing | GatewayStatus::Removing) {
            return Err(format!("The VPN gateway on {} is being installed or removed. Export when that is finished.", gateway.name));
        }
        let secrets = read_secrets(keychain, &vpn_accounts(&gateway.id))?;
        let row = VpnGateway {
            ca_cert: gateway.ca_cert.clone(),
            devices: vpn::devices(pool, &gateway.id).await?,
            domains: domains.iter().filter(|domain| domain.gateway_id == gateway.id).cloned().collect(),
            gateway,
        };
        contents.vpn_gateways.push(Item { row, secrets });
        contents.version = VERSION;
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
        let states = state::settings(pool, &row.id).await?;
        if states != Default::default() {
            contents.cluster_states.insert(row.id.clone(), states);
        }
        contents.cluster_setups.extend(setups::find(pool, &row.id).await?.filter(|setup| setup.status == setups::Status::Done));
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

    /// For what belongs to a row that was added.
    fn note<T>(&mut self, name: &str, written: Result<T, String>) {
        if let Err(e) = written {
            self.result.errors.push(format!("{name}: {e}"));
        }
    }

    async fn servers(&mut self, servers: Vec<Item<Server>>, own_limits: &BTreeMap<String, Limits>) {
        for Item { mut row, secrets } in servers {
            if self.is_here("servers", &row.id).await {
                continue;
            }
            // As for a server that is added by hand: without a keychain the database keeps them.
            let stashed = |account: String| secrets.get(&account).and_then(|value| stash(&account, value.as_bytes().to_vec()));
            row.ssh_key_encrypted = stashed(key_account(&row.id));
            row.password_encrypted = stashed(password_account(&row.id));
            let written = insert_server(self.pool, &row).await;
            self.finish("servers", &row.id, &row.name, written, &[], &secrets).await;
            if let Some(own) = own_limits.get(&row.id) {
                self.note(&row.name, limits::save(self.pool, Owner::Server, &row.id, own).await);
            }
        }
    }

    async fn projects(&mut self, projects: Vec<Item<Project>>) {
        for Item { mut row, secrets } in projects {
            if self.is_here("projects", &row.id).await {
                continue;
            }
            // Two computers must not both deploy the next commit.
            let auto_deploy = std::mem::take(&mut row.auto_deploy);
            let written = insert_project(self.pool, &row).await;
            let errors = self.result.errors.len();
            self.finish("projects", &row.id, &row.name, written, &project_accounts(&row.id), &secrets).await;
            if auto_deploy && self.result.errors.len() == errors {
                self.result.auto_deploy_off.push(row.name);
            }
        }
    }

    /// The ids of those that were not here.
    async fn clusters(&mut self, mut items: Vec<Item<Cluster>>, own_limits: &BTreeMap<String, Limits>) -> Vec<String> {
        let mut new = Vec::new();
        // A project can only be written once its cluster is there.
        items.sort_by_key(|item| item.row.part_of.is_some());
        for Item { row, secrets } in items {
            if self.is_here("clusters", &row.id).await {
                continue;
            }
            // Reached like the cluster on this computer, which can be another way than in the file.
            let written = match &row.part_of {
                Some(owner) => match clusters::find(self.pool, owner).await {
                    Ok(owner) => clusters::save(self.pool, &row.clone().reached_like(&owner)).await,
                    Err(_) => Err("Its cluster is not here".to_string()),
                },
                None => clusters::save(self.pool, &row).await,
            };
            self.finish("clusters", &row.id, &row.name, written, &cluster_accounts(&row.id), &secrets).await;
            if let Some(own) = own_limits.get(&row.id) {
                self.note(&row.name, limits::save(self.pool, Owner::Cluster, &row.id, own).await);
            }
            new.push(row.id);
        }
        new
    }

    async fn git_accounts(&mut self, accounts: Vec<Item<GitAccount>>) {
        for Item { row, secrets } in accounts {
            if self.is_here("git_accounts", &row.id).await {
                continue;
            }
            let written = crate::git::commands::insert(self.pool, &row).await;
            self.finish("git_accounts", &row.id, &row.name, written, &git_accounts(&row.id), &secrets).await;
        }
    }

    async fn dns_providers(&mut self, providers: Vec<Item<Provider>>) {
        for Item { row, secrets } in providers {
            if self.is_here("dns_providers", &row.id).await {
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
            let written = dns::insert(self.pool, &provider).await;
            self.finish("dns_providers", &provider.id, &provider.name, written, &[dns_account(&provider.id)], &secrets).await;
        }
    }

    async fn chart_sources(&mut self, sources: Vec<Item<Source>>) {
        for Item { row, secrets } in sources {
            // The same address can have been added here by hand, with another id.
            if matches!(charts::repository::find(self.pool, &row.address).await, Ok(Some(_))) {
                self.result.skipped += 1;
                continue;
            }
            let written = match charts::fetch::clean_address(&row.address) {
                Ok(address) => charts::repository::insert(self.pool, &row.id, &address, row.username.as_deref()).await,
                Err(e) => Err(e),
            };
            self.finish("chart_sources", &row.id, &row.address, written, &[charts::service::account(&row.id)], &secrets).await;
        }
    }

    /// After the servers, projects and clusters.
    async fn vpn_gateways(&mut self, gateways: Vec<Item<VpnGateway>>) {
        for Item { row, secrets } in gateways {
            let (id, name) = (row.gateway.id.clone(), format!("VPN gateway on {}", row.gateway.name));
            if self.is_here("vpn_gateways", &id).await {
                continue;
            }
            // Without them no device could be added or removed.
            if !vpn_accounts(&id).iter().all(|account| secrets.contains_key(account)) {
                self.result.errors.push(format!("{name}: the file does not hold its signing key"));
                continue;
            }
            let written = self.vpn_rows(row).await;
            self.finish("vpn_gateways", &id, &name, written, &vpn_accounts(&id), &secrets).await;
        }
    }

    async fn vpn_rows(&mut self, row: VpnGateway) -> Result<(), String> {
        vpn::insert(self.pool, &Gateway { ca_cert: row.ca_cert, ..row.gateway }).await?;
        for device in &row.devices {
            vpn::insert_device(self.pool, device).await?;
        }
        for mut domain in row.domains {
            // The project can be missing here.
            if let Some(project) = &domain.project_id {
                if crate::project::repository::find(self.pool, project).await.is_err() {
                    domain.project_id = None;
                }
            }
            // It can be on the list of another gateway here. The gateway is worth more than it.
            let written = vpn_domains::repository::insert(self.pool, &domain).await;
            self.note(&domain.domain, written);
        }
        Ok(())
    }

    async fn commands(&mut self, commands: Vec<SavedCommand>) {
        for command in commands {
            if self.is_here("saved_commands", &command.id).await {
                continue;
            }
            let (id, name) = (command.id.clone(), command.name.clone());
            let written = saved_commands::save(self.pool, command.into()).await.map(|_| ());
            self.finish("saved_commands", &id, &name, written, &[], &BTreeMap::new()).await;
        }
    }

    async fn sites(&mut self, sites: Vec<(String, i64)>, pages: &[(String, i64, String)]) {
        for (host, port) in sites {
            let page = pages.iter().find(|(h, p, _)| *h == host && *p == port).map_or("/", |(_, _, path)| path);
            let added = sqlx::query("INSERT OR IGNORE INTO watched_sites (id, host, port, path) VALUES (?, ?, ?, ?)")
                .bind(uuid::Uuid::new_v4().to_string())
                .bind(&host)
                .bind(port)
                .bind(page)
                .execute(self.pool)
                .await;
            match added {
                Ok(done) if done.rows_affected() > 0 => self.result.added += 1,
                Ok(_) => self.result.skipped += 1,
                Err(e) => self.result.errors.push(format!("{host}: {e}")),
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
    import.servers(contents.servers, &contents.limits).await;
    import.projects(contents.projects).await;
    // Only a cluster that came with this file: another one keeps its own settings.
    let new = import.clusters(contents.clusters, &contents.cluster_limits).await;
    for (id, backups) in contents.cluster_backups.iter().filter(|(id, _)| new.contains(id)) {
        import.note("Backups of a cluster", crate::backup::cluster::save(pool, id, backups).await);
    }
    for (id, states) in contents.cluster_states.iter().filter(|(id, _)| new.contains(id)) {
        import.note("Copies of a cluster's state", state::save(pool, id, states).await);
    }
    for setup in contents.cluster_setups.iter().filter(|setup| new.contains(&setup.id)) {
        import.note(&format!("Servers of {}", setup.name), setups::save(pool, setup).await);
    }
    import.git_accounts(contents.git_accounts).await;
    import.dns_providers(contents.dns_providers).await;
    import.chart_sources(contents.chart_sources).await;
    import.vpn_gateways(contents.vpn_gateways).await;
    import.commands(contents.commands).await;
    import.sites(contents.sites, &contents.pages).await;
    known_hosts::add_missing(&contents.known_hosts);
    Ok(import.result)
}

pub(crate) fn lock(contents: &impl Serialize, passphrase: String) -> Result<Vec<u8>, String> {
    let text = serde_json::to_vec(contents).map_err(map_err)?;
    age::encrypt(&age::scrypt::Recipient::new(SecretString::from(passphrase)), &text).map_err(map_err)
}

pub(crate) fn unlock<T: DeserializeOwned>(file: &[u8], passphrase: String) -> Result<T, String> {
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
    let contents: Contents = tokio::task::spawn_blocking(move || unlock(&file, passphrase)).await.map_err(map_err)??;
    add(pool.inner(), contents).await.map(Some)
}

#[cfg(test)]
#[path = "../tests/unit/transfer.rs"]
mod tests;
