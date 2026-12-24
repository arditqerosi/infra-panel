//! Live state of a cluster: one watch stream per resource kind feeds a local store, and every
//! change sends a fresh snapshot to the window. Nothing here refreshes on a timer except CPU and
//! memory, which the metrics API only offers as a value to fetch.

use crate::cluster::service::ClusterConn;
use crate::events::{emit, Emitter};
use crate::k8s::metrics;
use crate::k8s::snapshot::{self, Inputs};
use crate::runtime::model::{MetricsSnapshot, Snapshot};
use futures::StreamExt;
use k8s_openapi::api::apps::v1::{DaemonSet, Deployment, ReplicaSet, StatefulSet};
use k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use k8s_openapi::api::batch::v1::{CronJob, Job};
use k8s_openapi::api::core::v1::{Event, Node, Pod};
use kube::api::{ApiResource, DynamicObject, GroupVersionKind};
use kube::runtime::reflector::{self, Store};
use kube::runtime::{watcher, WatchStreamExt};
use kube::{Api, Client, Resource};
use serde::de::DeserializeOwned;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, Notify};
use tokio_util::sync::CancellationToken;

/// metrics-server takes a new sample about every 15 s; asking more often returns the same one.
const METRICS_EVERY: Duration = Duration::from_secs(15);
const DEBOUNCE: Duration = Duration::from_millis(250);

type Errors = Arc<std::sync::Mutex<BTreeMap<String, String>>>;

#[derive(Clone)]
struct Context {
    notify: Arc<Notify>,
    errors: Errors,
    cancel: CancellationToken,
}

pub struct WatchHandle {
    cancel: CancellationToken,
    namespaces: Option<Vec<String>>,
    errors: Errors,
    deployments: Store<Deployment>,
    statefulsets: Store<StatefulSet>,
    daemonsets: Store<DaemonSet>,
    replicasets: Store<ReplicaSet>,
    jobs: Store<Job>,
    cronjobs: Store<CronJob>,
    pods: Store<Pod>,
    nodes: Store<Node>,
    events: Store<Event>,
    hpas: Store<HorizontalPodAutoscaler>,
    scaled_objects: Option<Store<DynamicObject>>,
    metrics: Arc<std::sync::Mutex<Option<MetricsSnapshot>>>,
}

impl Drop for WatchHandle {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl WatchHandle {
    pub fn inputs(&self) -> Inputs {
        Inputs {
            deployments: self.deployments.state(),
            statefulsets: self.statefulsets.state(),
            daemonsets: self.daemonsets.state(),
            replicasets: self.replicasets.state(),
            jobs: self.jobs.state(),
            cronjobs: self.cronjobs.state(),
            pods: self.pods.state(),
            nodes: self.nodes.state(),
            events: self.events.state(),
            hpas: self.hpas.state(),
            scaled_objects: self
                .scaled_objects
                .as_ref()
                .map(Store::state)
                .unwrap_or_default(),
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let errors = self
            .errors
            .lock()
            .unwrap()
            .iter()
            .map(|(kind, error)| format!("{kind}: {error}"))
            .collect();
        snapshot::build(&self.inputs(), self.namespaces.as_deref(), errors)
    }

    pub fn metrics(&self) -> Option<MetricsSnapshot> {
        self.metrics.lock().unwrap().clone()
    }
}

fn spawn_reflector<K>(api: Api<K>, label: &'static str, ctx: &Context) -> Store<K>
where
    K: Resource<DynamicType = ()> + Clone + DeserializeOwned + std::fmt::Debug + Send + Sync + 'static,
{
    let (reader, writer) = reflector::store::<K>();
    drive(reflector::reflector(writer, watcher(api, watcher::Config::default())), label, ctx);
    reader
}

fn drive<K, S>(stream: S, label: &'static str, ctx: &Context)
where
    K: Send + 'static,
    S: futures::Stream<Item = Result<watcher::Event<K>, watcher::Error>> + Send + 'static,
{
    let ctx = ctx.clone();
    tokio::spawn(async move {
        let stream = stream.default_backoff();
        futures::pin_mut!(stream);
        loop {
            let item = tokio::select! {
                _ = ctx.cancel.cancelled() => break,
                item = stream.next() => item,
            };
            match item {
                Some(Ok(_)) => {
                    ctx.errors.lock().unwrap().remove(label);
                }
                Some(Err(error)) => {
                    ctx.errors
                        .lock()
                        .unwrap()
                        .insert(label.to_string(), error.to_string());
                }
                None => break,
            }
            ctx.notify.notify_one();
        }
    });
}

pub fn scaled_object_resource() -> ApiResource {
    ApiResource::from_gvk_with_plural(
        &GroupVersionKind::gvk("keda.sh", "v1alpha1", "ScaledObject"),
        "scaledobjects",
    )
}

pub async fn has_keda(client: &Client) -> bool {
    client
        .list_api_group_resources("keda.sh/v1alpha1")
        .await
        .is_ok_and(|list| list.resources.iter().any(|r| r.name == "scaledobjects"))
}

async fn start(conn: Arc<ClusterConn>, emitter: Emitter) -> Arc<WatchHandle> {
    let client = conn.client.clone();
    let cluster_id = conn.cluster.id.clone();
    let ctx = Context {
        notify: Arc::new(Notify::new()),
        errors: Arc::new(std::sync::Mutex::new(BTreeMap::new())),
        cancel: CancellationToken::new(),
    };

    let scaled_objects = if has_keda(&client).await {
        let resource = scaled_object_resource();
        let api: Api<DynamicObject> = Api::all_with(client.clone(), &resource);
        let writer = reflector::store::Writer::<DynamicObject>::new(resource);
        let reader = writer.as_reader();
        drive(
            reflector::reflector(writer, watcher(api, watcher::Config::default())),
            "scaledobjects",
            &ctx,
        );
        Some(reader)
    } else {
        None
    };

    let handle = Arc::new(WatchHandle {
        cancel: ctx.cancel.clone(),
        namespaces: conn.cluster.namespace_list(),
        errors: ctx.errors.clone(),
        deployments: spawn_reflector(Api::all(client.clone()), "deployments", &ctx),
        statefulsets: spawn_reflector(Api::all(client.clone()), "statefulsets", &ctx),
        daemonsets: spawn_reflector(Api::all(client.clone()), "daemonsets", &ctx),
        replicasets: spawn_reflector(Api::all(client.clone()), "replicasets", &ctx),
        jobs: spawn_reflector(Api::all(client.clone()), "jobs", &ctx),
        cronjobs: spawn_reflector(Api::all(client.clone()), "cronjobs", &ctx),
        pods: spawn_reflector(Api::all(client.clone()), "pods", &ctx),
        nodes: spawn_reflector(Api::all(client.clone()), "nodes", &ctx),
        events: spawn_reflector(Api::all(client.clone()), "events", &ctx),
        hpas: spawn_reflector(Api::all(client.clone()), "horizontalpodautoscalers", &ctx),
        scaled_objects,
        metrics: Arc::new(std::sync::Mutex::new(None)),
    });

    // The first snapshot should already hold the workloads, not an empty list.
    let _ = tokio::time::timeout(Duration::from_secs(8), async {
        let _ = tokio::join!(
            handle.deployments.wait_until_ready(),
            handle.statefulsets.wait_until_ready(),
            handle.replicasets.wait_until_ready(),
            handle.pods.wait_until_ready(),
            handle.nodes.wait_until_ready(),
        );
    })
    .await;

    // Workloads: a snapshot after every burst of changes.
    {
        let handle = Arc::downgrade(&handle);
        let ctx = ctx.clone();
        let emitter = emitter.clone();
        let event = format!("workloads:{cluster_id}");
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = ctx.cancel.cancelled() => break,
                    _ = ctx.notify.notified() => {}
                }
                tokio::time::sleep(DEBOUNCE).await;
                let Some(handle) = handle.upgrade() else { break };
                emit(&emitter, &event, &handle.snapshot());
            }
        });
    }

    // CPU and memory.
    {
        let weak = Arc::downgrade(&handle);
        let cancel = ctx.cancel.clone();
        let event = format!("metrics:{cluster_id}");
        tokio::spawn(async move {
            loop {
                let Some(handle) = weak.upgrade() else { break };
                let snapshot =
                    metrics::collect(&client, &handle.inputs(), handle.namespaces.as_deref()).await;
                *handle.metrics.lock().unwrap() = Some(snapshot.clone());
                drop(handle);
                emit(&emitter, &event, &snapshot);
                tokio::select! {
                    _ = cancel.cancelled() => break,
                    _ = tokio::time::sleep(METRICS_EVERY) => {}
                }
            }
        });
    }

    handle
}

#[derive(Default)]
pub struct WatchManager {
    watches: Mutex<HashMap<String, Arc<WatchHandle>>>,
}

pub type SharedWatchManager = Arc<WatchManager>;

impl WatchManager {
    /// The running watch of a cluster, started on first use.
    pub async fn ensure(&self, conn: Arc<ClusterConn>, emitter: Emitter) -> Arc<WatchHandle> {
        let mut watches = self.watches.lock().await;
        if let Some(handle) = watches.get(&conn.cluster.id) {
            return handle.clone();
        }
        let id = conn.cluster.id.clone();
        let handle = start(conn, emitter).await;
        watches.insert(id, handle.clone());
        handle
    }

    /// The watch of a cluster when one runs.
    pub async fn get(&self, cluster_id: &str) -> Option<Arc<WatchHandle>> {
        self.watches.lock().await.get(cluster_id).cloned()
    }

    pub async fn running(&self) -> Vec<(String, Arc<WatchHandle>)> {
        self.watches.lock().await.iter().map(|(id, handle)| (id.clone(), handle.clone())).collect()
    }

    pub async fn stop(&self, cluster_id: &str) {
        self.watches.lock().await.remove(cluster_id);
    }
}
