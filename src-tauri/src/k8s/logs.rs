use crate::events::{emit, Emitter};
use futures::{AsyncBufReadExt, StreamExt};
use k8s_openapi::api::core::v1::Pod;
use kube::api::LogParams;
use kube::{Api, Client};
use serde::Serialize;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[derive(Serialize)]
pub struct LogBatch {
    pub lines: Vec<String>,
    pub done: bool,
    pub error: Option<String>,
}

pub async fn last_lines(client: &Client, namespace: &str, pod: &str, container: Option<String>, count: i64) -> kube::Result<String> {
    let params = LogParams { tail_lines: Some(count), container, ..Default::default() };
    Api::<Pod>::namespaced(client.clone(), namespace).logs(pod, &params).await
}

/// Follows a container's log and sends the lines in small batches, so a chatty pod does not
/// flood the window with one event per line.
pub async fn follow(
    client: Client,
    namespace: String,
    pod: String,
    container: Option<String>,
    tail: i64,
    previous: bool,
    emitter: Emitter,
    event: String,
    cancel: CancellationToken,
) {
    let params = LogParams {
        follow: !previous,
        tail_lines: Some(tail),
        container,
        previous,
        ..Default::default()
    };
    let reader = match Api::<Pod>::namespaced(client, &namespace)
        .log_stream(&pod, &params)
        .await
    {
        Ok(reader) => reader,
        Err(e) => {
            emit(
                &emitter,
                &event,
                &LogBatch {
                    lines: Vec::new(),
                    done: true,
                    error: Some(e.to_string()),
                },
            );
            return;
        }
    };

    let mut lines = reader.lines();
    let mut pending: Vec<String> = Vec::new();
    let mut flush = tokio::time::interval(Duration::from_millis(100));
    let mut error = None;

    loop {
        tokio::select! {
            _ = cancel.cancelled() => return,
            _ = flush.tick() => {
                if !pending.is_empty() {
                    emit(&emitter, &event, &LogBatch { lines: std::mem::take(&mut pending), done: false, error: None });
                }
            }
            line = lines.next() => match line {
                Some(Ok(line)) => {
                    pending.push(line);
                    if pending.len() >= 500 {
                        emit(&emitter, &event, &LogBatch { lines: std::mem::take(&mut pending), done: false, error: None });
                    }
                }
                Some(Err(e)) => {
                    error = Some(e.to_string());
                    break;
                }
                None => break,
            }
        }
    }

    emit(
        &emitter,
        &event,
        &LogBatch {
            lines: pending,
            done: true,
            error,
        },
    );
}
