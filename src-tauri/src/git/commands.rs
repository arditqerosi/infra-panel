use crate::ci::host::{Answer, Failure};
use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::git::providers::{self, host_and_path, provider, Commit, GitProvider, Repo};
use crate::git::GitAccount;
use crate::project::model::Project;
use crate::secrets;
use chrono::Utc;
use std::future::Future;
use std::sync::Arc;
use tauri::State;
use uuid::Uuid;

pub fn token_account(id: &str) -> String {
    format!("git:{id}:token")
}

async fn accounts(pool: &DbPool) -> Result<Vec<GitAccount>, String> {
    sqlx::query_as::<_, GitAccount>("SELECT * FROM git_accounts ORDER BY provider, name")
        .fetch_all(pool)
        .await
        .map_err(map_err)
}

fn open(account: &GitAccount) -> Result<Box<dyn GitProvider>, String> {
    let token = secrets::get_string(&token_account(&account.id))?.ok_or("The account has no saved token")?;
    provider(&account.provider, &account.login, &account.address, &token)
}

/// Asks the accounts on a repository's host, one after the other: another one may see what this one
/// cannot. Only a refusal leads to the next account, so that nothing is started twice. `None` when
/// no account is on that host.
pub async fn ask<T, F, Fut>(pool: &DbPool, repo_url: Option<&str>, call: F) -> Answer<Option<T>>
where
    F: Fn(Arc<dyn GitProvider>, String) -> Fut,
    Fut: Future<Output = Answer<T>>,
{
    let Some((host, path)) = repo_url.and_then(host_and_path) else { return Ok(None) };
    let mut refused = None;
    for account in accounts(pool).await.map_err(Failure::other)? {
        let Some(path) = providers::path_at(&account.provider, &account.address, &host, &path) else {
            continue;
        };
        let provider = open(&account).map_err(Failure::other)?;
        match call(Arc::from(provider), path.to_string()).await {
            Ok(answer) => return Ok(Some(answer)),
            Err(e) if e.refused => refused = Some(e),
            Err(e) => return Err(e),
        }
    }
    refused.map_or(Ok(None), Err)
}

#[tauri::command]
pub async fn list_git_accounts(pool: State<'_, DbPool>) -> CmdResult<Vec<GitAccount>> {
    accounts(pool.inner()).await
}

/// Signs in with an access token and keeps it in the keychain when the host accepts it.
#[tauri::command]
pub async fn add_git_account(
    pool: State<'_, DbPool>,
    provider: String,
    login: String,
    address: String,
    token: String,
) -> CmdResult<GitAccount> {
    let (login, token) = (login.trim(), token.trim());
    let address = if provider == "gitlab" { providers::clean_address(&address)? } else { String::new() };
    let name = providers::provider(&provider, login, &address, token)?.user().await?;
    let account = GitAccount {
        id: Uuid::new_v4().to_string(),
        provider,
        name,
        login: login.to_string(),
        address,
        created_at: Utc::now().to_rfc3339(),
    };
    secrets::set(&token_account(&account.id), token.as_bytes())?;
    insert(pool.inner(), &account).await?;
    Ok(account)
}

pub async fn insert(pool: &DbPool, account: &GitAccount) -> Result<(), String> {
    sqlx::query("INSERT INTO git_accounts (id, provider, name, login, address, created_at) VALUES (?, ?, ?, ?, ?, ?)")
        .bind(&account.id)
        .bind(&account.provider)
        .bind(&account.name)
        .bind(&account.login)
        .bind(&account.address)
        .bind(&account.created_at)
        .execute(pool)
        .await
        .map_err(map_err)?;
    Ok(())
}

#[tauri::command]
pub async fn delete_git_account(pool: State<'_, DbPool>, id: String) -> CmdResult<()> {
    sqlx::query("DELETE FROM git_accounts WHERE id = ?")
        .bind(&id)
        .execute(pool.inner())
        .await
        .map_err(map_err)?;
    secrets::delete(&token_account(&id))
}

#[tauri::command]
pub async fn list_git_repos(pool: State<'_, DbPool>, account_id: String) -> CmdResult<Vec<Repo>> {
    let account = accounts(pool.inner())
        .await?
        .into_iter()
        .find(|a| a.id == account_id)
        .ok_or("Account not found")?;
    open(&account)?.repos().await
}

/// The newest commit on a project's branch. `None` when no account matches its repository.
#[tauri::command]
pub async fn latest_commit(pool: State<'_, DbPool>, project_id: String) -> CmdResult<Option<Commit>> {
    let project = sqlx::query_as::<_, Project>("SELECT * FROM projects WHERE id = ?")
        .bind(&project_id)
        .fetch_optional(pool.inner())
        .await
        .map_err(map_err)?
        .ok_or("Project not found")?;
    let branch = project.branch.as_str();
    // Any trouble with one account is a reason to try the next.
    ask(pool.inner(), project.repo_url.as_deref(), |host, repo| async move {
        host.latest_commit(&repo, branch).await.map_err(Failure::refusal)
    })
    .await
    .map_err(|e| e.text)
}
