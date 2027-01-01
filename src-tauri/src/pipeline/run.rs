//! One deploy of a cluster from start to end: prepared, run step by step, recorded.

use crate::audit;
use crate::cluster::model::{Cluster, ACCESS_SSH_TUNNEL};
use crate::cluster::repository as cluster_repository;
use crate::cluster::service::{ensure_writable, read_kubeconfig, SharedClusterManager};
use crate::db::DbPool;
use crate::error::map_err;
use crate::notify;
use crate::events::{emit, Emitter};
use crate::k8s::lease;
use crate::pipeline::executor::Executor;
use crate::pipeline::model::{PipelineEvent, PipelineRun, RunDetail};
use crate::pipeline::registry::{self, ImageCheck};
use crate::pipeline::repository::{self, BACKUP_STEP, OWN_STEPS};
use crate::pipeline::runner::{self, Observer, Part, PlannedStep};
use crate::pipeline::versions::valid_version;
use crate::profile::{self, model::Profile};
use crate::secrets;
use async_trait::async_trait;
use chrono::Utc;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tauri::AppHandle;
use tokio::sync::Mutex;
use uuid::Uuid;

/// Runs in progress: cluster id → (run id, the flag that asks it to stop after its step).
#[derive(Default)]
pub struct PipelineRegistry {
    pub(super) running: Mutex<HashMap<String, (String, Arc<AtomicBool>)>>,
    /// Clusters in which a package or a secret is being changed.
    changing: std::sync::Mutex<Vec<String>>,
}

/// Deploys wait while this lives.
pub(crate) struct Changing {
    runs: SharedPipelineRegistry,
    ids: Vec<String>,
    locks: Vec<lease::LeaseGuard>,
}

impl Changing {
    pub async fn release(mut self) {
        for lock in std::mem::take(&mut self.locks) {
            lock.release().await;
        }
    }
}

impl Drop for Changing {
    fn drop(&mut self) {
        if let Ok(mut changing) = self.runs.changing.lock() {
            for id in &self.ids {
                if let Some(at) = changing.iter().position(|one| one == id) {
                    changing.swap_remove(at);
                }
            }
        }
    }
}

impl PipelineRegistry {
    pub async fn is_running(&self, cluster_id: &str) -> bool {
        self.running.lock().await.contains_key(cluster_id)
    }

    fn is_changing(&self, cluster_id: &str) -> bool {
        self.changing.lock().map_or(true, |changing| changing.iter().any(|id| id == cluster_id))
    }
}

pub type SharedPipelineRegistry = Arc<PipelineRegistry>;

pub(super) fn registry_account(cluster_id: &str) -> String {
    format!("cluster:{cluster_id}:registry")
}

pub(crate) fn registry_credentials(cluster_id: &str) -> Option<(String, String)> {
    let saved = secrets::get_string(&registry_account(cluster_id)).ok()??;
    let (user, token) = saved.split_once('\n')?;
    Some((user.to_string(), token.to_string()))
}

pub(super) fn repo(cluster: &Cluster) -> Result<&str, String> {
    cluster
        .repo_path
        .as_deref()
        .filter(|p| !p.is_empty())
        .ok_or_else(|| "This cluster has no repository path".to_string())
}

pub(super) async fn image_checks(cluster_id: &str, profile: &Profile, version: &str) -> Vec<ImageCheck> {
    let Some(spec) = &profile.versions else {
        return Vec::new();
    };
    if spec.images.is_empty() {
        return Vec::new();
    }
    let tag = spec.image_tag.replace("{version}", version);
    registry::check(&spec.images, &tag, registry_credentials(cluster_id)).await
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
    part: Part<'_>,
) -> Result<Prepared, String> {
    valid_version(version)?;
    let cluster = cluster_repository::find(pool, cluster_id).await?;
    ensure_writable(&cluster)?;
    // A run uses the profile of the version it deploys, also when it goes on; one step again uses what is
    // checked out, which is what that step's script is too.
    let profile = profile::load(pool, &cluster, (!matches!(part, Part::Only(_))).then_some(version))
        .await?
        .profile;
    let pipeline = profile.pipeline.clone().ok_or("The profile has no pipeline")?;
    let executor = Executor::for_cluster(pool, &cluster).await?;
    let steps = runner::plan(&pipeline, &executor, repo(&cluster)?, version, part)?;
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
                lease::acquire_if_possible(&conn.client, &spec.namespace, &spec.name, &holder(&run.id)).await
            }
            .await;
            match taken {
                Ok(guard) => guard,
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
    /// The run to go on with. Its version and kind count, not those above.
    pub continue_run: Option<String>,
    pub skip_image_check: bool,
    /// Chosen by the window, so it can listen for `pipeline:<id>` before the first line is sent.
    pub run_id: Option<String>,
}

/// Which cluster and folder the commands of this entry reach now. Its id stays the same when the person
/// changes its connection, or the current context of a kubeconfig.
fn target(cluster: &Cluster) -> Result<String, String> {
    let text = |value: &Option<String>| value.clone().unwrap_or_default();
    let place = if cluster.access_kind == ACCESS_SSH_TUNNEL {
        vec![text(&cluster.server_id), text(&cluster.remote_kubeconfig_path), text(&cluster.context)]
    } else {
        let config = read_kubeconfig(cluster.kubeconfig_path.as_deref())?;
        let context = cluster.context.clone().filter(|c| !c.is_empty()).or(config.current_context).unwrap_or_default();
        let named = config.contexts.iter().find(|c| c.name == context).and_then(|c| c.context.as_ref()).map(|c| c.cluster.clone());
        let server = config.clusters.iter().find(|c| Some(&c.name) == named.as_ref()).and_then(|c| c.cluster.as_ref()).and_then(|c| c.server.clone());
        vec![context, server.unwrap_or_default()]
    };
    serde_json::to_string(&(&cluster.access_kind, place, text(&cluster.repo_path))).map_err(map_err)
}

/// A run to go on with, and the step to go on from.
struct Earlier {
    detail: RunDetail,
    step: String,
    position: i64,
}

async fn earlier(pool: &DbPool, cluster_id: &str, run_id: &str) -> Result<Earlier, String> {
    let detail = repository::detail(pool, run_id).await?;
    if detail.run.cluster_id != cluster_id {
        return Err("That run belongs to another cluster".to_string());
    }
    let step = detail.continue_from.clone().ok_or("This run cannot be continued. Deploy from the start instead.")?;
    let position = detail.steps.iter().find(|s| s.step_id == step).map_or(0, |s| s.position);
    Ok(Earlier { detail, step, position })
}

/// What was done before only counts when the steps are still the same ones.
fn same_steps(earlier: &RunDetail, profile: &Profile) -> bool {
    let now = profile.pipeline.iter().flat_map(|p| &p.steps).map(|s| s.id.as_str());
    earlier.steps.iter().map(|s| s.step_id.as_str()).filter(|id| !OWN_STEPS.contains(id)).eq(now)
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
    let Start { mut version, mut kind, only_step, continue_run, skip_image_check, run_id } = start;
    let target = target(&cluster_repository::find(pool, cluster_id).await?)?;
    let earlier = match &continue_run {
        Some(id) => Some(earlier(pool, cluster_id, id).await?),
        None => None,
    };
    if let Some(earlier) = &earlier {
        if repository::target(pool, &earlier.detail.run.id).await?.as_ref() != Some(&target) {
            return Err("The connection or the repository path of this cluster has changed since that run. Deploy from the start instead.".to_string());
        }
        version = earlier.detail.run.version.clone();
        kind = earlier.detail.run.kind.clone();
    }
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
    let part = match (&earlier, &only_step) {
        (Some(earlier), _) => Part::From(&earlier.step),
        (None, Some(step)) => Part::Only(step),
        (None, None) => Part::Whole,
    };
    let mut prepared = prepare(pool, cluster_id, &version, part).await?;
    if earlier.as_ref().is_some_and(|earlier| !same_steps(&earlier.detail, &prepared.profile)) {
        return Err("The steps of the pipeline have changed since that run. Deploy from the start instead.".to_string());
    }
    // A run that goes on has its backup from before its first step.
    if part == Part::Whole && crate::backup::cluster::settings(pool, cluster_id).await?.before_deploy {
        prepared.backup_to = Some(crate::data_dir(app).join("backups"));
    }

    if part == Part::Whole && !skip_image_check {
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
        // A package change looks here after it registered itself, so one of the two stops.
        if registry.is_changing(cluster_id) {
            return Err("A package or a secret of this cluster is being changed".to_string());
        }
        // A restore looks here after it took its lock, so one of the two stops.
        if crate::backup::service::is_busy(cluster_id) {
            return Err("A backup or a restore of this cluster is running".to_string());
        }
        running.insert(cluster_id.to_string(), (run.id.clone(), stop.clone()));
    }

    let inserted = async {
        // Again, now that nothing else can start: a newer run may have ended meanwhile.
        if let Some(id) = &continue_run {
            self::earlier(pool, cluster_id, id).await?;
        }
        // All or nothing: a run without its steps would stay open.
        let mut tx = pool.begin().await.map_err(map_err)?;
        sqlx::query("INSERT INTO pipeline_runs (id, cluster_id, version, kind, status, started_at, target) VALUES (?, ?, ?, ?, ?, ?, ?)")
            .bind(&run.id)
            .bind(&run.cluster_id)
            .bind(&run.version)
            .bind(&run.kind)
            .bind(&run.status)
            .bind(&run.started_at)
            .bind(&target)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
        if prepared.backup_to.is_some() {
            sqlx::query("INSERT INTO pipeline_steps (run_id, step_id, position, name, status) VALUES (?, ?, -1, 'Back up databases', 'pending')")
                .bind(&run.id)
                .bind(BACKUP_STEP)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
        }
        if let Some(earlier) = &earlier {
            repository::keep_done(&mut tx, &run.id, &earlier.detail.run.id, earlier.position).await?;
        }
        let first = earlier.as_ref().map_or(0, |earlier| earlier.position);
        for (position, step) in prepared.steps.iter().enumerate() {
            sqlx::query("INSERT INTO pipeline_steps (run_id, step_id, position, name, status) VALUES (?, ?, ?, ?, 'pending')")
                .bind(&run.id)
                .bind(&step.id)
                .bind(first + position as i64)
                .bind(&step.name)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
        }
        tx.commit().await.map_err(map_err)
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
        let detail = only_step.map(|step| format!("step={step}")).or(earlier.map(|earlier| format!("continued from step={}", earlier.step)));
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

pub(super) async fn lock_spec(pool: &DbPool, cluster: &Cluster) -> Result<Option<crate::profile::model::Lock>, String> {
    Ok(profile::load(pool, cluster, None)
        .await?
        .profile
        .pipeline
        .and_then(|p| p.lock))
}

/// Refuses while someone deploys to the cluster, from this app or from anywhere that takes the lock.
pub(crate) async fn ensure_no_deploy(pool: &DbPool, conn: &crate::cluster::service::ClusterConn, runs: &PipelineRegistry) -> Result<(), String> {
    let entries = crate::cluster::repository::overlapping(pool, &conn.cluster).await?;
    ensure_not_running(&entries, runs).await?;
    for entry in &entries {
        // One without a profile has no lock.
        let Ok(Some(spec)) = lock_spec(pool, entry).await else { continue };
        if let Some(lock) = lease::status(&conn.client, &spec.namespace, &spec.name).await?.filter(|lock| !lock.expired) {
            return Err(format!("{} deploys {} now", lock.holder, entry.name));
        }
    }
    Ok(())
}

/// Keeps deploys away while a package or a secret changes: those of this app, and with the lock of each
/// project also those of others.
pub(crate) async fn hold_deploys(pool: &DbPool, conn: &crate::cluster::service::ClusterConn, runs: &SharedPipelineRegistry) -> Result<Changing, String> {
    let entries = crate::cluster::repository::overlapping(pool, &conn.cluster).await?;
    let ids: Vec<String> = entries.iter().map(|entry| entry.id.clone()).collect();
    runs.changing.lock().map_err(|e| e.to_string())?.extend(ids.clone());
    let mut held = Changing { runs: runs.clone(), ids, locks: Vec::new() };
    ensure_no_deploy(pool, conn, runs).await?;
    let holder = holder(&uuid::Uuid::new_v4().to_string());
    let mut taken = Vec::new();
    for entry in &entries {
        // One without a profile has no lock.
        let Ok(Some(spec)) = lock_spec(pool, entry).await else { continue };
        let lock = (spec.namespace, spec.name);
        if taken.contains(&lock) {
            continue;
        }
        match lease::acquire_if_possible(&conn.client, &lock.0, &lock.1, &holder).await {
            Ok(guard) => held.locks.extend(guard),
            Err(e) => {
                held.release().await;
                return Err(e);
            }
        }
        taken.push(lock);
    }
    Ok(held)
}

/// Only the deploys of this app.
pub(crate) async fn ensure_not_running(entries: &[Cluster], runs: &PipelineRegistry) -> Result<(), String> {
    for entry in entries {
        if runs.is_running(&entry.id).await {
            return Err(format!("{} is being deployed. Try again when the deploy has ended.", entry.name));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/pipeline/run.rs"]
mod tests;
