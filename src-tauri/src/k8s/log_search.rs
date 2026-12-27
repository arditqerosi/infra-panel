//! Searches the logs of many pods at once.

use crate::server::logs::{checked_text, LogHit, LogHits, ANSWER_WITHIN, LONGEST_MINUTES, MAX_LINE, PER_CONTAINER};
use futures::{AsyncBufReadExt, StreamExt};
use k8s_openapi::api::core::v1::Pod;
use kube::api::LogParams;
use kube::{Api, Client};
use std::collections::VecDeque;
use std::sync::Arc;

const AT_ONCE: usize = 8;

struct Source {
    namespace: String,
    pod: String,
    container: String,
    /// The log from before the last restart: often the one that tells why.
    previous: bool,
}

/// Every container of the pods, and once more for one that was restarted.
fn sources(pods: &[Arc<Pod>], namespaces: Option<&[String]>) -> Vec<Source> {
    let mut found = Vec::new();
    for pod in pods {
        let namespace = pod.metadata.namespace.clone().unwrap_or_default();
        if namespaces.is_some_and(|only| !only.contains(&namespace)) {
            continue;
        }
        let Some(status) = &pod.status else { continue };
        for container in status.init_container_statuses.iter().chain(&status.container_statuses).flatten() {
            let started = container.state.as_ref().is_some_and(|s| s.running.is_some() || s.terminated.is_some());
            for previous in [false, true] {
                if if previous { container.restart_count > 0 } else { started } {
                    found.push(Source {
                        namespace: namespace.clone(),
                        pod: pod.metadata.name.clone().unwrap_or_default(),
                        container: container.name.clone(),
                        previous,
                    });
                }
            }
        }
    }
    found
}

/// The newest matches of one log, and whether there were more. It never holds more than those.
async fn matches(client: &Client, source: &Source, text: &str, seconds: i64) -> Result<(Vec<(String, String)>, bool), String> {
    let params = LogParams {
        container: Some(source.container.clone()),
        previous: source.previous,
        since_seconds: Some(seconds),
        timestamps: true,
        ..Default::default()
    };
    let reader = Api::<Pod>::namespaced(client.clone(), &source.namespace)
        .log_stream(&source.pod, &params)
        .await
        .map_err(|e| e.to_string())?;
    futures::pin_mut!(reader);
    let (mut found, mut more, mut bytes) = (VecDeque::new(), false, Vec::new());
    loop {
        bytes.clear();
        // Bytes, and not `lines()`: that one stops at the first that is not UTF-8.
        if reader.read_until(b'\n', &mut bytes).await.map_err(|e| e.to_string())? == 0 {
            break;
        }
        let line = String::from_utf8_lossy(&bytes);
        let Some((at, line)) = line.trim_end_matches(['\r', '\n']).split_once(' ') else { continue };
        if !line.to_lowercase().contains(text) {
            continue;
        }
        if found.len() == PER_CONTAINER {
            found.pop_front();
            more = true;
        }
        found.push_back((at.to_string(), line.chars().take(MAX_LINE).collect()));
    }
    Ok((found.into(), more))
}

pub async fn search(client: &Client, pods: &[Arc<Pod>], namespaces: Option<&[String]>, text: &str, minutes: i64) -> Result<LogHits, String> {
    let text = checked_text(text)?.to_lowercase();
    let seconds = minutes.clamp(1, LONGEST_MINUTES) * 60;
    let sources = sources(pods, namespaces);
    let mut result = LogHits { containers: sources.iter().filter(|s| !s.previous).count(), ..Default::default() };
    let text = text.as_str();
    let looks = futures::stream::iter(sources)
        .map(|source| async move {
            let look = matches(client, &source, text, seconds).await;
            (source, look)
        })
        .buffer_unordered(AT_ONCE);
    let all: Vec<_> = tokio::time::timeout(ANSWER_WITHIN, looks.collect())
        .await
        .map_err(|_| "The search took too long. Choose a shorter time or one namespace.".to_string())?;

    for (source, look) in all {
        let name = format!("{}/{}/{}", source.namespace, source.pod, source.container);
        match look {
            Ok((lines, more)) => {
                if more {
                    result.cut.push(name.clone());
                }
                result.hits.extend(lines.into_iter().map(|(at, line)| LogHit { container: name.clone(), at, line }));
            }
            // The node may have removed the log from before a restart already.
            Err(_) if source.previous => {}
            Err(e) => result.unread.push(format!("{name}: {e}")),
        }
    }
    result.hits.sort_by(|a, b| b.at.cmp(&a.at));
    result.cut.sort();
    result.cut.dedup();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_restarted_container_is_read_twice_and_a_waiting_one_not_at_all() {
        let state = |name: &str, state: &str, restarts: i32| json!({ "name": name, "image": "i", "imageID": "", "ready": true, "restartCount": restarts, "state": { state: {} } });
        let pod: Pod = serde_json::from_value(json!({
            "metadata": { "name": "p", "namespace": "shop" },
            "status": { "containerStatuses": [state("web", "running", 2), state("side", "waiting", 0)] }
        }))
        .unwrap();
        let pods = [Arc::new(pod)];
        let names = |only: Option<&[String]>| sources(&pods, only).iter().map(|s| (s.container.clone(), s.previous)).collect::<Vec<_>>();
        assert_eq!(names(None), [("web".to_string(), false), ("web".to_string(), true)]);
        assert!(names(Some(&["other".to_string()])).is_empty());
    }
}
