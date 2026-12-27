use crate::audit;
use crate::cluster::model::Cluster;
use crate::cluster::repository as cluster_repository;
use crate::cluster::service::{ensure_writable, SharedClusterManager};
use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::notify;
use crate::events::{emit, Emitter};
use crate::k8s::lease::{self, LockInfo};
use crate::pipeline::executor::Executor;
use crate::pipeline::model::{PipelineEvent, PipelineRun, RunDetail, RunPage};
use crate::pipeline::registry::{self, ImageCheck};
use crate::pipeline::runner::{self, Observer, PlannedStep};
use crate::pipeline::versions::{self, valid_version, Version};
use crate::pipeline::repository;
use crate::profile::{self, model::Profile};
use crate::secrets;
use async_trait::async_trait;
use chrono::Utc;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, State};
use tokio::sync::Mutex;
use uuid::Uuid;

/// Runs in progress: cluster id → (run id, the flag that asks it to stop after its step).
#[derive(Default)]
pub struct PipelineRegistry {
    running: Mutex<HashMap<String, (String, Arc<AtomicBool>)>>,
}

impl PipelineRegistry {
    pub async fn is_running(&self, cluster_id: &str) -> bool {
        self.running.lock().await.contains_key(cluster_id)
    }
}

/// The step the app adds itself when the cluster's databases are backed up before a deploy.
const BACKUP_STEP: &str = "panel-backup";

pub type SharedPipelineRegistry = Arc<PipelineRegistry>;

fn registry_account(cluster_id: &str) -> String {
    format!("cluster:{cluster_id}:registry")
}

pub(crate) fn registry_credentials(cluster_id: &str) -> Option<(String, String)> {
    let saved = secrets::get_string(&registry_account(cluster_id)).ok()??;
    let (user, token) = saved.split_once('\n')?;
    Some((user.to_string(), token.to_string()))
}

fn repo(cluster: &Cluster) -> Result<&str, String> {
    cluster
        .repo_path
        .as_deref()
        .filter(|p| !p.is_empty())
        .ok_or_else(|| "This cluster has no repository path".to_string())
}

#[tauri::command]
pub async fn list_versions(pool: State<'_, DbPool>, cluster_id: String) -> CmdResult<Vec<Version>> {
    let cluster = cluster_repository::find(pool.inner(), &cluster_id).await?;
    let loaded = profile::load(pool.inner(), &cluster, None).await?;
    let spec = loaded
        .profile
        .versions
        .ok_or("The profile has no `versions` section")?;
    let executor = Executor::for_cluster(pool.inner(), &cluster).await?;
    versions::list(&executor, repo(&cluster)?, &spec).await
}

async fn image_checks(cluster_id: &str, profile: &Profile, version: &str) -> Vec<ImageCheck> {
    let Some(spec) = &profile.versions else {
        return Vec::new();
    };
    if spec.images.is_empty() {
        return Vec::new();
    }
    let tag = spec.image_tag.replace("{version}", version);
    registry::check(&spec.images, &tag, registry_credentials(cluster_id)).await
}

/// Whether the images of a version are in the registry. An empty list = the profile names none.
#[tauri::command]
pub async fn check_version_images(
    pool: State<'_, DbPool>,
    cluster_id: String,
    version: String,
) -> CmdResult<Vec<ImageCheck>> {
    valid_version(&version)?;
    let cluster = cluster_repository::find(pool.inner(), &cluster_id).await?;
    let loaded = profile::load(pool.inner(), &cluster, None).await?;
    Ok(image_checks(&cluster_id, &loaded.profile, &version).await)
}

#[tauri::command]
pub async fn set_registry_credentials(cluster_id: String, username: String, token: String) -> CmdResult<()> {
    if token.trim().is_empty() {
        return secrets::delete(&registry_account(&cluster_id));
    }
    secrets::set(
        &registry_account(&cluster_id),
        format!("{}\n{}", username.trim(), token.trim()).as_bytes(),
    )
}

#[tauri::command]
pub async fn has_registry_credentials(cluster_id: String) -> CmdResult<bool> {
    Ok(registry_credentials(&cluster_id).is_some())
}

struct RunObserver {
    pool: DbPool,
    emitter: Emitter,
    event: String,
}

#[async_trait]
impl Observer for RunObserver {
    async fn step_started(&mut self, step_id: &str) {
        let _ = sqlx::query("UPDATE pipeline_steps SET status = 'running', started_at = ? WHERE run_id = ? AND step_id = ?")
            .bind(Utc::now().to_rfc3339())
            .bind(self.event.trim_start_matches("pipeline:"))
            .bind(step_id)
            .execute(&self.pool)
            .await;
        emit(
            &self.emitter,
            &self.event,
            &PipelineEvent {
                step_id: Some(step_id.to_string()),
                status: Some("running".to_string()),
                line: None,
                done: false,
                error: None,
            },
        );
    }

    fn line(&mut self, step_id: &str, line: &str) {
        emit(
            &self.emitter,
            &self.event,
            &PipelineEvent {
                step_id: Some(step_id.to_string()),
                status: None,
                line: Some(line.to_string()),
                done: false,
                error: None,
            },
        );
    }

    async fn step_finished(&mut self, step_id: &str, status: &str, log: &str) {
        let _ = sqlx::query("UPDATE pipeline_steps SET status = ?, finished_at = ?, log = ? WHERE run_id = ? AND step_id = ?")
            .bind(status)
            .bind(Utc::now().to_rfc3339())
            .bind(log)
            .bind(self.event.trim_start_matches("pipeline:"))
            .bind(step_id)
            .execute(&self.pool)
            .await;
        emit(
            &self.emitter,
            &self.event,
            &PipelineEvent {
                step_id: Some(step_id.to_string()),
                status: Some(status.to_string()),
                line: None,
                done: false,
                error: None,
            },
        );
    }
}

fn holder(run_id: &str) -> String {
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "someone".to_string());
    format!("panel:{user}:{}", &run_id[..8])
}

/// Everything a run needs, decided before it starts.
pub struct Prepared {
    pub profile: Profile,
    pub executor: Executor,
    pub steps: Vec<PlannedStep>,
    /// Where to keep the backups that are made first, if any are.
    pub backup_to: Option<PathBuf>,
}

pub async fn prepare(
    pool: &DbPool,
    cluster_id: &str,
    version: &str,
    only_step: Option<&str>,
) -> Result<Prepared, String> {
    valid_version(version)?;
    let cluster = cluster_repository::find(pool, cluster_id).await?;
    ensure_writable(&cluster)?;
    // A whole run uses the profile of the version it deploys; one step again uses what is
    // checked out, which is what that step's script is too.
    let profile = profile::load(pool, &cluster, only_step.is_none().then_some(version))
        .await?
        .profile;
    let pipeline = profile.pipeline.clone().ok_or("The profile has no pipeline")?;
    let executor = Executor::for_cluster(pool, &cluster).await?;
    let steps = runner::plan(&pipeline, &executor, repo(&cluster)?, version, only_step)?;
    Ok(Prepared {
        profile,
        executor,
        steps,
        backup_to: None,
    })
}

/// Runs a prepared pipeline to its end and records every step.
pub async fn run(
    pool: DbPool,
    clusters: SharedClusterManager,
    emitter: Emitter,
    prepared: Prepared,
    run: PipelineRun,
    stop: Arc<AtomicBool>,
) -> runner::Outcome {
    let event = format!("pipeline:{}", run.id);
    let mut observer = RunObserver {
        pool: pool.clone(),
        emitter: emitter.clone(),
        event: event.clone(),
    };

    let lock_spec = prepared.profile.pipeline.as_ref().and_then(|p| p.lock.clone());
    let lock = match lock_spec {
        Some(spec) => {
            let taken = async {
                let conn = clusters.get(&pool, &run.cluster_id).await?;
                lease::acquire(&conn.client, &spec.namespace, &spec.name, &holder(&run.id)).await
            }
            .await;
            match taken {
                Ok(guard) => Some(guard),
                Err(error) => {
                    for step in &prepared.steps {
                        observer.step_finished(&step.id, "skipped", "").await;
                    }
                    return runner::Outcome {
                        status: "failed",
                        error: Some(error),
                    };
                }
            }
        }
        None => None,
    };

    if let Some(root) = &prepared.backup_to {
        observer.step_started(BACKUP_STEP).await;
        let made = async {
            let conn = clusters.get(&pool, &run.cluster_id).await?;
            crate::backup::cluster::before_deploy(&conn, root).await
        }
        .await;
        let (status, log) = match &made {
            Ok(lines) => ("success", lines.join("\n")),
            Err(error) => ("failed", error.clone()),
        };
        log.lines().for_each(|line| observer.line(BACKUP_STEP, line));
        observer.step_finished(BACKUP_STEP, status, &log).await;
        if made.is_err() {
            for step in &prepared.steps {
                observer.step_finished(&step.id, "skipped", "").await;
            }
            if let Some(lock) = lock {
                lock.release().await;
            }
            return runner::Outcome {
                status: "failed",
                error: Some("The databases could not be backed up, so nothing was deployed".to_string()),
            };
        }
    }

    let outcome = runner::execute(&prepared.steps, &prepared.executor, &mut observer, &stop).await;
    if let Some(lock) = lock {
        lock.release().await;
    }
    outcome
}

async fn cluster_name(pool: &DbPool, cluster_id: &str) -> String {
    crate::cluster::repository::find(pool, cluster_id)
        .await
        .map_or_else(|_| "Cluster".to_string(), |cluster| cluster.name)
}

/// What a run is asked to do.
#[derive(Default)]
pub(crate) struct Start {
    pub version: String,
    /// `deploy`, `rollback` or `step`
    pub kind: String,
    pub only_step: Option<String>,
    pub skip_image_check: bool,
    /// Chosen by the window, so it can listen for `pipeline:<id>` before the first line is sent.
    pub run_id: Option<String>,
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn start_pipeline(
    app: AppHandle,
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    registry: State<'_, SharedPipelineRegistry>,
    cluster_id: String,
    version: String,
    kind: String,
    only_step: Option<String>,
    skip_image_check: Option<bool>,
    run_id: Option<String>,
) -> CmdResult<PipelineRun> {
    let start = Start { version, kind, only_step, skip_image_check: skip_image_check.unwrap_or(false), run_id };
    begin(&app, pool.inner(), clusters.inner(), registry.inner(), &cluster_id, start).await
}

/// Starts a run and returns as soon as it goes.
pub(crate) async fn begin(
    app: &AppHandle,
    pool: &DbPool,
    clusters: &SharedClusterManager,
    registry: &SharedPipelineRegistry,
    cluster_id: &str,
    start: Start,
) -> Result<PipelineRun, String> {
    let Start { version, kind, only_step, skip_image_check, run_id } = start;
    let run_id = match run_id {
        Some(id) => Uuid::parse_str(&id).map_err(|_| "The run id is not a UUID")?.to_string(),
        None => Uuid::new_v4().to_string(),
    };
    if !["deploy", "rollback", "step"].contains(&kind.as_str()) {
        return Err("Unknown run kind".to_string());
    }
    if (kind == "step") != only_step.is_some() {
        return Err("A step run names its step; a deploy or rollback does not".to_string());
    }
    let mut prepared = prepare(pool, cluster_id, &version, only_step.as_deref()).await?;
    if kind != "step" && crate::backup::cluster::settings(pool, cluster_id).await?.before_deploy {
        prepared.backup_to = Some(crate::data_dir(app).join("backups"));
    }

    if kind != "step" && !skip_image_check {
        let missing: Vec<String> = image_checks(cluster_id, &prepared.profile, &version)
            .await
            .into_iter()
            .filter(|check| !check.present)
            .map(|check| match check.error {
                Some(error) => format!("{}:{} ({error})", check.image, check.tag),
                None => format!("{}:{}", check.image, check.tag),
            })
            .collect();
        if !missing.is_empty() {
            return Err(format!("Not found in the registry, or not readable: {}", missing.join(", ")));
        }
    }

    let run = PipelineRun {
        id: run_id,
        cluster_id: cluster_id.to_string(),
        version: version.clone(),
        kind: kind.clone(),
        status: "running".to_string(),
        started_at: Utc::now().to_rfc3339(),
        finished_at: None,
        error: None,
    };
    let stop = Arc::new(AtomicBool::new(false));
    {
        let mut running = registry.running.lock().await;
        if running.contains_key(cluster_id) {
            return Err("A run is already in progress on this cluster".to_string());
        }
        // A restore looks here after it took its lock, so one of the two stops.
        if crate::backup::service::is_busy(cluster_id) {
            return Err("A backup or a restore of this cluster is running".to_string());
        }
        running.insert(cluster_id.to_string(), (run.id.clone(), stop.clone()));
    }

    let inserted = async {
        sqlx::query("INSERT INTO pipeline_runs (id, cluster_id, version, kind, status, started_at) VALUES (?, ?, ?, ?, ?, ?)")
            .bind(&run.id)
            .bind(&run.cluster_id)
            .bind(&run.version)
            .bind(&run.kind)
            .bind(&run.status)
            .bind(&run.started_at)
            .execute(pool)
            .await
            .map_err(map_err)?;
        if prepared.backup_to.is_some() {
            sqlx::query("INSERT INTO pipeline_steps (run_id, step_id, position, name, status) VALUES (?, ?, -1, 'Back up databases', 'pending')")
                .bind(&run.id)
                .bind(BACKUP_STEP)
                .execute(pool)
                .await
                .map_err(map_err)?;
        }
        for (position, step) in prepared.steps.iter().enumerate() {
            sqlx::query("INSERT INTO pipeline_steps (run_id, step_id, position, name, status) VALUES (?, ?, ?, ?, 'pending')")
                .bind(&run.id)
                .bind(&step.id)
                .bind(position as i64)
                .bind(&step.name)
                .execute(pool)
                .await
                .map_err(map_err)?;
        }
        Ok::<(), String>(())
    }
    .await;
    if let Err(error) = inserted {
        registry.running.lock().await.remove(cluster_id);
        return Err(error);
    }

    let cluster_name = cluster_name(pool, cluster_id).await;
    let pool_bg = pool.clone();
    let clusters_bg = clusters.clone();
    let registry_bg = registry.clone();
    let emitter: Emitter = Arc::new(app.clone());
    let app = app.clone();
    let run_bg = run.clone();
    tauri::async_runtime::spawn(async move {
        let event = format!("pipeline:{}", run_bg.id);
        let target = format!("{} {}", run_bg.kind, run_bg.version);
        let detail = only_step.map(|step| format!("step={step}"));
        let outcome = self::run(
            pool_bg.clone(),
            clusters_bg,
            emitter.clone(),
            prepared,
            run_bg.clone(),
            stop,
        )
        .await;

        let _ = sqlx::query("UPDATE pipeline_runs SET status = ?, finished_at = ?, error = ? WHERE id = ?")
            .bind(outcome.status)
            .bind(Utc::now().to_rfc3339())
            .bind(&outcome.error)
            .bind(&run_bg.id)
            .execute(&pool_bg)
            .await;
        registry_bg.running.lock().await.remove(&run_bg.cluster_id);

        let result = match outcome.status {
            "success" => Ok(()),
            _ => Err(outcome.error.clone().unwrap_or_else(|| outcome.status.to_string())),
        };
        audit::record(&pool_bg, "cluster", &run_bg.cluster_id, "pipeline", &target, detail, &result).await;
        let title = if result.is_ok() { "Pipeline finished" } else { "Pipeline failed" };
        notify::send(&app, title, &format!("{cluster_name}: {target}"));
        emit(
            &emitter,
            &event,
            &PipelineEvent {
                step_id: None,
                status: Some(outcome.status.to_string()),
                line: None,
                done: true,
                error: outcome.error,
            },
        );
    });

    Ok(run)
}

/// Asks a run to stop. It ends after the step that is running: a step is never cut in half.
#[tauri::command]
pub async fn stop_pipeline(registry: State<'_, SharedPipelineRegistry>, run_id: String) -> CmdResult<()> {
    let running = registry.running.lock().await;
    match running.values().find(|(id, _)| *id == run_id) {
        Some((_, stop)) => {
            stop.store(true, Ordering::Relaxed);
            Ok(())
        }
        None => Err("That run is not in progress".to_string()),
    }
}

#[tauri::command]
pub async fn list_pipeline_runs(
    pool: State<'_, DbPool>,
    cluster_id: String,
    limit: i64,
    offset: i64,
    search: Option<String>,
) -> CmdResult<RunPage> {
    repository::list(pool.inner(), &cluster_id, limit, offset, &search.unwrap_or_default()).await
}

#[tauri::command]
pub async fn get_pipeline_run(pool: State<'_, DbPool>, run_id: String) -> CmdResult<RunDetail> {
    repository::detail(pool.inner(), &run_id).await
}

async fn lock_spec(pool: &DbPool, cluster: &Cluster) -> Result<Option<crate::profile::model::Lock>, String> {
    Ok(profile::load(pool, cluster, None)
        .await?
        .profile
        .pipeline
        .and_then(|p| p.lock))
}

/// Refuses while someone deploys to the cluster, from this app or from anywhere that takes the lock.
pub(crate) async fn ensure_no_deploy(pool: &DbPool, conn: &crate::cluster::service::ClusterConn, runs: &PipelineRegistry) -> Result<(), String> {
    if runs.is_running(&conn.cluster.id).await {
        return Err("The cluster is being deployed to".to_string());
    }
    // A cluster without a profile has no lock.
    let Ok(Some(spec)) = lock_spec(pool, &conn.cluster).await else { return Ok(()) };
    match lease::status(&conn.client, &spec.namespace, &spec.name).await? {
        Some(lock) if !lock.expired => Err(format!("{} deploys to this cluster now", lock.holder)),
        _ => Ok(()),
    }
}

#[tauri::command]
pub async fn deploy_lock_status(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
) -> CmdResult<Option<LockInfo>> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let Some(spec) = lock_spec(pool.inner(), &conn.cluster).await? else {
        return Ok(None);
    };
    lease::status(&conn.client, &spec.namespace, &spec.name).await
}

#[tauri::command]
pub async fn force_release_deploy_lock(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
) -> CmdResult<()> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    ensure_writable(&conn.cluster)?;
    let spec = lock_spec(pool.inner(), &conn.cluster)
        .await?
        .ok_or("The profile has no deploy lock")?;
    let result = lease::force_release(&conn.client, &spec.namespace, &spec.name).await;
    audit::record(
        pool.inner(),
        "cluster",
        &cluster_id,
        "force-release-lock",
        &format!("{}/{}", spec.namespace, spec.name),
        None,
        &result,
    )
    .await;
    result
}
