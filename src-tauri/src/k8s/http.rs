//! HTTP to a service inside the cluster (Prometheus, Alertmanager, an error tracker), carried by
//! a port-forward.

use crate::k8s::portforward::{self, ServiceRef};
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use kube::Client;
use serde::de::DeserializeOwned;
use std::time::Duration;

pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
    /// The `Link` header: where a paged API names its next and previous page.
    pub link: Option<String>,
}

pub async fn request(
    client: &Client,
    target: &ServiceRef,
    method: &str,
    path: &str,
    headers: &[(&str, String)],
    body: Option<Vec<u8>>,
) -> Result<HttpResponse, String> {
    let exchange = async {
        let stream = portforward::open(client, target).await?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .map_err(|e| format!("{target}: {e}"))?;
        tokio::spawn(connection);

        let mut builder = http::Request::builder()
            .method(method)
            .uri(path)
            // The service's full name inside the cluster: what an application that checks the Host
            // header (Django's ALLOWED_HOSTS) is set up to accept from other services.
            .header(http::header::HOST, format!("{}.{}.svc.cluster.local", target.service, target.namespace))
            .header(http::header::ACCEPT, "application/json")
            .header(http::header::CONNECTION, "close");
        if body.is_some() {
            builder = builder.header(http::header::CONTENT_TYPE, "application/json");
        }
        for (name, value) in headers {
            builder = builder.header(*name, value);
        }
        let request = builder
            .body(Full::new(Bytes::from(body.unwrap_or_default())))
            .map_err(|e| e.to_string())?;

        let response = sender
            .send_request(request)
            .await
            .map_err(|e| format!("{target}: {e}"))?;
        let status = response.status().as_u16();
        let link = response
            .headers()
            .get(http::header::LINK)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let body = response
            .into_body()
            .collect()
            .await
            .map_err(|e| format!("{target}: {e}"))?
            .to_bytes()
            .to_vec();
        Ok(HttpResponse { status, body, link })
    };
    tokio::time::timeout(Duration::from_secs(30), exchange)
        .await
        .map_err(|_| format!("{target} did not answer in 30 s"))?
}

pub async fn json<T: DeserializeOwned>(
    client: &Client,
    target: &ServiceRef,
    method: &str,
    path: &str,
    headers: &[(&str, String)],
    body: Option<&serde_json::Value>,
) -> Result<T, String> {
    let body = body.map(|value| value.to_string().into_bytes());
    let response = request(client, target, method, path, headers, body).await?;
    if !(200..300).contains(&response.status) {
        let text = String::from_utf8_lossy(&response.body);
        return Err(format!(
            "{target} answered {}: {}",
            response.status,
            text.chars().take(300).collect::<String>()
        ));
    }
    serde_json::from_slice(&response.body).map_err(|e| format!("{target}: unexpected answer: {e}"))
}

/// Percent-encodes a query value.
pub fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::encode;

    #[test]
    fn encodes_promql() {
        assert_eq!(
            encode("sum(rate(http_requests_total{job=\"api\"}[1m]))"),
            "sum%28rate%28http_requests_total%7Bjob%3D%22api%22%7D%5B1m%5D%29%29"
        );
    }
}
