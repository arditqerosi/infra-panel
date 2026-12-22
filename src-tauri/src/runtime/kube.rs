use crate::events::Emitter;
use crate::k8s::snapshot::{self, Inputs};
use crate::k8s::{actions, autoscale, exec, logs, metrics, watch};
use crate::runtime::model::{split_id, LogTarget, MetricsSnapshot, ShellTarget, Snapshot};
use crate::runtime::shell::ShellHandle;
use crate::runtime::Runtime;
use async_trait::async_trait;
use kube::api::{DynamicObject, ListParams};
use kube::{Api, Client, Resource};
use serde::de::DeserializeOwned;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

pub struct KubeRuntime {
    pub client: Client,
    pub namespaces: Option<Vec<String>>,
}

async fn list<K>(client: &Client, errors: &mut Vec<String>, label: &str) -> Vec<Arc<K>>
where
    K: Resource<DynamicType = ()> + Clone + DeserializeOwned + std::fmt::Debug,
{
    match Api::<K>::all(client.clone()).list(&ListParams::default()).await {
        Ok(list) => list.items.into_iter().map(Arc::new).collect(),
        Err(e) => {
            errors.push(format!("{label}: {e}"));
            Vec::new()
        }
    }
}

impl KubeRuntime {
    /// One read of every kind, for callers that have no running watch.
    pub async fn inputs(&self) -> (Inputs, Vec<String>) {
        let client = &self.client;
        let mut errors = Vec::new();
        let scaled_objects = if watch::has_keda(client).await {
            Api::<DynamicObject>::all_with(client.clone(), &watch::scaled_object_resource())
                .list(&ListParams::default())
                .await
                .map(|list| list.items.into_iter().map(Arc::new).collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let inputs = Inputs {
            deployments: list(client, &mut errors, "deployments").await,
            statefulsets: list(client, &mut errors, "statefulsets").await,
            daemonsets: list(client, &mut errors, "daemonsets").await,
            replicasets: list(client, &mut errors, "replicasets").await,
            jobs: list(client, &mut errors, "jobs").await,
            cronjobs: list(client, &mut errors, "cronjobs").await,
            pods: list(client, &mut errors, "pods").await,
            nodes: list(client, &mut errors, "nodes").await,
            events: list(client, &mut errors, "events").await,
            hpas: list(client, &mut errors, "horizontalpodautoscalers").await,
            scaled_objects,
        };
        (inputs, errors)
    }
}

#[async_trait]
impl Runtime for KubeRuntime {
    async fn workloads(&self) -> Result<Snapshot, String> {
        let (inputs, errors) = self.inputs().await;
        Ok(snapshot::build(&inputs, self.namespaces.as_deref(), errors))
    }

    async fn logs(&self, target: LogTarget, emitter: Emitter, event: String, cancel: CancellationToken) {
        logs::follow(
            self.client.clone(),
            target.namespace.unwrap_or_default(),
            target.instance,
            target.container,
            target.tail.unwrap_or(500),
            target.previous,
            emitter,
            event,
            cancel,
        )
        .await;
    }

    async fn shell(&self, target: ShellTarget, emitter: Emitter, session_id: String) -> Result<ShellHandle, String> {
        exec::start(
            self.client.clone(),
            target.namespace.as_deref().unwrap_or("default"),
            &target.instance,
            target.container,
            target.cols,
            target.rows,
            emitter,
            session_id,
        )
        .await
    }

    /// Refuses a workload an autoscaler owns, unless that autoscaler is already paused: then the
    /// number it holds is moved. Pausing is a separate, explicit step.
    async fn scale(&self, workload_id: &str, replicas: i32) -> Result<(), String> {
        let (kind, namespace, name) = split_id(workload_id)?;
        match autoscale::find(&self.client, namespace, kind, name).await? {
            Some(owner) if owner.paused() => autoscale::pause(&self.client, namespace, &owner, replicas).await,
            Some(owner) => Err(format!(
                "{name} is scaled by {}. Pause autoscaling first, or the number is put back within seconds.",
                owner.describe()
            )),
            None => actions::scale(&self.client, kind, namespace, name, replicas).await,
        }
    }

    async fn restart(&self, workload_id: &str) -> Result<(), String> {
        let (kind, namespace, name) = split_id(workload_id)?;
        actions::restart(&self.client, kind, namespace, name).await
    }

    async fn metrics(&self) -> Result<MetricsSnapshot, String> {
        let (inputs, _) = self.inputs().await;
        Ok(metrics::collect(&self.client, &inputs, self.namespaces.as_deref()).await)
    }
}
