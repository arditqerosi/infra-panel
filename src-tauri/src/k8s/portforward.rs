//! Reaches a Service inside the cluster through the API server (the same path as
//! `kubectl port-forward`), so nothing has to be exposed and NetworkPolicies stay as they are.

use crate::k8s::snapshot::pod_status;
use crate::tunnel::Remote;
use k8s_openapi::api::core::v1::{Pod, Service};
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use kube::api::{ListParams, Portforwarder};
use kube::{Api, Client};
use serde::{Deserialize, Deserializer, Serialize};
use std::pin::Pin;
use std::str::FromStr;
use std::sync::Arc;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, DuplexStream, ReadBuf};

/// `namespace/service:port`. A `pod/<name>` in place of the service targets one pod.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ServiceRef {
    pub namespace: String,
    pub service: String,
    pub port: u16,
}

impl FromStr for ServiceRef {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, String> {
        let bad = || format!("Expected namespace/service:port, got '{value}'");
        let (namespace, rest) = value.split_once('/').ok_or_else(bad)?;
        let (service, port) = rest.rsplit_once(':').ok_or_else(bad)?;
        if namespace.is_empty() || service.is_empty() {
            return Err(bad());
        }
        Ok(Self {
            namespace: namespace.to_string(),
            service: service.to_string(),
            port: port.parse().map_err(|_| bad())?,
        })
    }
}

impl std::fmt::Display for ServiceRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}:{}", self.namespace, self.service, self.port)
    }
}

impl<'de> Deserialize<'de> for ServiceRef {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Form {
            Text(String),
            Parts {
                namespace: String,
                service: String,
                port: u16,
            },
        }
        match Form::deserialize(deserializer)? {
            Form::Text(text) => text.parse().map_err(serde::de::Error::custom),
            Form::Parts {
                namespace,
                service,
                port,
            } => Ok(Self {
                namespace,
                service,
                port,
            }),
        }
    }
}

/// One forwarded connection. Dropping it ends the forward.
pub struct Forwarded {
    stream: DuplexStream,
    forwarder: Portforwarder,
}

impl Drop for Forwarded {
    fn drop(&mut self) {
        self.forwarder.abort();
    }
}

impl AsyncRead for Forwarded {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl AsyncWrite for Forwarded {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

/// The pod and container port a service port leads to.
async fn resolve(client: &Client, target: &ServiceRef) -> Result<(String, u16), String> {
    if let Some(pod) = target.service.strip_prefix("pod/") {
        return Ok((pod.to_string(), target.port));
    }

    let service = Api::<Service>::namespaced(client.clone(), &target.namespace)
        .get(&target.service)
        .await
        .map_err(|e| format!("Service {target}: {e}"))?;
    let spec = service.spec.ok_or_else(|| format!("Service {target} has no spec"))?;
    let port = spec
        .ports
        .unwrap_or_default()
        .into_iter()
        .find(|p| p.port == target.port as i32)
        .ok_or_else(|| format!("Service {} has no port {}", target.service, target.port))?;
    let selector = spec
        .selector
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Service {} selects no pods", target.service))?
        .into_iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(",");

    let pods = Api::<Pod>::namespaced(client.clone(), &target.namespace)
        .list(&ListParams::default().labels(&selector))
        .await
        .map_err(|e| format!("Pods of {target}: {e}"))?;
    let pod = pods
        .items
        .into_iter()
        .find(|p| pod_status(p).1)
        .ok_or_else(|| format!("No ready pod behind {}/{}", target.namespace, target.service))?;

    let container_port = match port.target_port {
        Some(IntOrString::Int(number)) => number as u16,
        Some(IntOrString::String(name)) => pod
            .spec
            .iter()
            .flat_map(|spec| spec.containers.iter())
            .flat_map(|c| c.ports.iter().flatten())
            .find(|p| p.name.as_deref() == Some(name.as_str()))
            .map(|p| p.container_port as u16)
            .ok_or_else(|| format!("No container port named {name}"))?,
        None => target.port,
    };
    Ok((pod.metadata.name.unwrap_or_default(), container_port))
}

pub async fn open(client: &Client, target: &ServiceRef) -> Result<Forwarded, String> {
    let (pod, port) = resolve(client, target).await?;
    let mut forwarder = Api::<Pod>::namespaced(client.clone(), &target.namespace)
        .portforward(&pod, &[port])
        .await
        .map_err(|e| format!("Port-forward to {pod}:{port}: {e}"))?;
    let stream = forwarder
        .take_stream(port)
        .ok_or_else(|| "The port-forward gave no stream".to_string())?;
    Ok(Forwarded { stream, forwarder })
}

/// For a local listener: every accepted connection gets its own forward.
pub fn dial(client: Client, target: ServiceRef) -> crate::tunnel::Dial {
    Arc::new(move || {
        let client = client.clone();
        let target = target.clone();
        Box::pin(async move {
            let stream = open(&client, &target).await?;
            Ok(Box::new(stream) as Box<dyn Remote>)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_short_form() {
        let parsed: ServiceRef = "monitoring/prometheus:9090".parse().unwrap();
        assert_eq!(parsed.namespace, "monitoring");
        assert_eq!(parsed.service, "prometheus");
        assert_eq!(parsed.port, 9090);
        assert_eq!(parsed.to_string(), "monitoring/prometheus:9090");
        assert_eq!(
            "platform/pod/postgres-0:5432".parse::<ServiceRef>().unwrap().service,
            "pod/postgres-0"
        );
    }

    #[test]
    fn refuses_incomplete_targets() {
        assert!("prometheus:9090".parse::<ServiceRef>().is_err());
        assert!("monitoring/prometheus".parse::<ServiceRef>().is_err());
        assert!("monitoring/prometheus:http".parse::<ServiceRef>().is_err());
    }

    #[test]
    fn reads_both_yaml_forms() {
        let short: ServiceRef = serde_norway::from_str("platform/postgres:5432").unwrap();
        let long: ServiceRef =
            serde_norway::from_str("{ namespace: platform, service: postgres, port: 5432 }").unwrap();
        assert_eq!(short, long);
    }
}
