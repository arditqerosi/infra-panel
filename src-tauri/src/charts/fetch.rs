//! Looks up what a chart source offers, and downloads one chart. It is done here and not where
//! Helm runs: so the password of a source never leaves this computer, and what the preview showed
//! is the same file that is installed.

use super::index::{self, MAX_VERSIONS};
use super::model::{Chart, ChartVersion};
use super::versions::{is_stable, newest_first};
use crate::pipeline::registry::token_url;
use reqwest::redirect::Policy;
use reqwest::{Client, Response, StatusCode, Url};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::time::Duration;

const MAX_INDEX: usize = 64 << 20;
/// Helm keeps the chart in a Secret, which holds 1 MiB. This leaves room for what it leaves out.
const MAX_CHART: usize = 20 << 20;
const MAX_ANSWER: usize = 4 << 20;
const MAX_PAGES: usize = 20;
const MANIFEST: &str = "application/vnd.oci.image.manifest.v1+json";
const CHART_LAYER: &str = "application/vnd.cncf.helm.chart.content.v1.tar+gzip";

#[derive(Clone)]
pub struct Login {
    pub username: String,
    pub password: String,
}

fn is_this_computer(url: &Url) -> bool {
    matches!(url.host_str(), Some("localhost" | "127.0.0.1"))
}

/// The address in one spelling, or why it cannot be used.
pub fn clean_address(address: &str) -> Result<String, String> {
    let address = address.trim().trim_end_matches('/').trim_end_matches("/index.yaml");
    let url = Url::parse(address).map_err(|_| "Give the whole address, such as https://charts.example.com or oci://ghcr.io/example/chart")?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Leave the sign-in out of the address and use its own fields".to_string());
    }
    if url.query().is_some() || url.fragment().is_some() || url.host_str().is_none() {
        return Err("The address may only have a host and a path".to_string());
    }
    match url.scheme() {
        "https" => {}
        "oci" if url.path().trim_matches('/').is_empty() => return Err("An oci:// address names one chart, such as oci://ghcr.io/example/chart".to_string()),
        "oci" => {}
        "http" if is_this_computer(&url) => {}
        "http" => return Err("Use https: over http anybody on the way can change a chart".to_string()),
        _ => return Err("The address must start with https:// or oci://".to_string()),
    }
    Ok(address.to_string())
}

fn client() -> Result<Client, String> {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(90))
        .redirect(Policy::custom(|attempt| {
            if attempt.previous().len() > 10 {
                attempt.error("too many redirects")
            } else if attempt.url().scheme() == "https" || is_this_computer(attempt.url()) {
                attempt.follow()
            } else {
                attempt.error("it leads to an address without https")
            }
        }))
        .user_agent("deployment")
        .build()
        .map_err(|e| e.to_string())
}

/// Without the address: it can carry a signature that opens a private file.
fn network(e: reqwest::Error) -> String {
    let e = e.without_url();
    if e.is_redirect() {
        "It leads to an address without https, or in a circle".to_string()
    } else if e.is_timeout() {
        "It did not answer in time".to_string()
    } else if e.is_connect() {
        "It cannot be reached".to_string()
    } else {
        format!("The download failed: {e}")
    }
}

fn accepted(response: Response, signed_in: bool) -> Result<Response, String> {
    match response.status() {
        status if status.is_success() => Ok(response),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN if signed_in => Err("It refused the sign-in".to_string()),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err("It wants a sign-in, or there is nothing at this address".to_string()),
        StatusCode::NOT_FOUND => Err("There is nothing at this address".to_string()),
        status => Err(format!("It answered {status}")),
    }
}

async fn body(mut response: Response, limit: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network)? {
        if bytes.len() + chunk.len() > limit {
            return Err(format!("It is larger than {} MB", limit >> 20));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn check_digest(bytes: &[u8], digest: &str) -> Result<(), String> {
    let found = format!("{:x}", Sha256::digest(bytes));
    if digest.trim_start_matches("sha256:").eq_ignore_ascii_case(&found) {
        Ok(())
    } else {
        Err("The downloaded chart is not the one that its source lists (the checksum is another). Nothing was done.".to_string())
    }
}

/// Where a chart of a repository is. The sign-in goes only to the repository itself.
fn chart_url(address: &str, url: &str) -> Result<(Url, bool), String> {
    let base = Url::parse(&format!("{address}/")).map_err(|e| e.to_string())?;
    let url = base.join(url).map_err(|_| "Its source gives an address that cannot be read")?;
    if url.scheme() != "https" && !(is_this_computer(&base) && is_this_computer(&url)) {
        return Err("Its source wants to send the chart without https".to_string());
    }
    let same = url.origin() == base.origin();
    Ok((url, same))
}

/// One chart in a registry.
struct Registry<'a> {
    http: Client,
    base: String,
    host: String,
    chart: String,
    login: Option<&'a Login>,
    token: Option<String>,
}

#[derive(Deserialize)]
struct Tags {
    tags: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct Manifest {
    #[serde(default)]
    layers: Vec<Layer>,
    #[serde(default)]
    annotations: HashMap<String, String>,
}

#[derive(Deserialize)]
struct Layer {
    #[serde(rename = "mediaType")]
    media_type: String,
    digest: String,
}

impl<'a> Registry<'a> {
    fn new(address: &str, login: Option<&'a Login>) -> Result<Self, String> {
        let path = address.strip_prefix("oci://").ok_or("Not a registry")?;
        let (host, repository) = path.split_once('/').ok_or("An oci:// address names one chart")?;
        let scheme = if host.starts_with("localhost") || host.starts_with("127.0.0.1") { "http" } else { "https" };
        let host = if host == "docker.io" { "registry-1.docker.io" } else { host };
        let chart = repository.rsplit('/').next().unwrap_or(repository).to_string();
        Ok(Self { http: client()?, base: format!("{scheme}://{host}/v2/{repository}"), host: format!("{scheme}://{host}"), chart, login, token: None })
    }

    async fn sign_in(&mut self, challenge: &str) -> Result<(), String> {
        let url = token_url(challenge).ok_or("The registry asks for a sign-in this app does not know")?;
        let known = Url::parse(&url).is_ok_and(|url| url.scheme() == "https" || is_this_computer(&url));
        if !known {
            return Err("The registry wants the sign-in without https".to_string());
        }
        let mut request = self.http.get(&url);
        if let Some(login) = self.login {
            request = request.basic_auth(&login.username, Some(&login.password));
        }
        let response = accepted(request.send().await.map_err(network)?, self.login.is_some())?;
        let answer: serde_json::Value = serde_json::from_slice(&body(response, MAX_ANSWER).await?).map_err(|_| "The registry gave no token")?;
        let token = answer["token"].as_str().or_else(|| answer["access_token"].as_str()).ok_or("The registry gave no token")?;
        self.token = Some(token.to_string());
        Ok(())
    }

    async fn get(&mut self, url: &str, accept: &str) -> Result<Response, String> {
        for again in [false, true] {
            let mut request = self.http.get(url).header("Accept", accept);
            request = match (&self.token, self.login) {
                (Some(token), _) => request.bearer_auth(token),
                // A registry that asks for `Basic` gives no token.
                (None, Some(login)) if again => request.basic_auth(&login.username, Some(&login.password)),
                _ => request,
            };
            let response = request.send().await.map_err(network)?;
            if response.status() != StatusCode::UNAUTHORIZED || again {
                return accepted(response, self.login.is_some());
            }
            let challenge = response.headers().get("www-authenticate").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
            if challenge.to_lowercase().starts_with("bearer") {
                self.sign_in(&challenge).await?;
            }
        }
        Err("It refused the sign-in".to_string())
    }

    async fn tags(&mut self) -> Result<Vec<String>, String> {
        let mut tags = Vec::new();
        let mut next = Some(format!("{}/tags/list?n=1000", self.base));
        for _ in 0..MAX_PAGES {
            let Some(url) = next.take() else { break };
            let response = self.get(&url, "application/json").await?;
            // `</v2/…/tags/list?last=…>; rel="next"`, on this registry only.
            next = response
                .headers()
                .get("link")
                .and_then(|link| link.to_str().ok())
                .and_then(|link| link.split_once('<')?.1.split_once('>'))
                .filter(|(path, _)| path.starts_with('/'))
                .map(|(path, _)| format!("{}{path}", self.host));
            let page: Tags = serde_json::from_slice(&body(response, MAX_ANSWER).await?).map_err(|_| "The registry gave no list of versions")?;
            tags.extend(page.tags.unwrap_or_default());
        }
        Ok(tags)
    }

    /// `+` is not allowed in a tag, so Helm writes `_`.
    async fn manifest(&mut self, version: &str) -> Result<Manifest, String> {
        let url = format!("{}/manifests/{}", self.base, version.replace('+', "_"));
        let response = self.get(&url, MANIFEST).await?;
        serde_json::from_slice(&body(response, MAX_ANSWER).await?).map_err(|_| "The registry gave no manifest".to_string())
    }

    async fn look_up(&mut self) -> Result<Vec<Chart>, String> {
        let mut versions: Vec<String> = self.tags().await?.into_iter().map(|tag| tag.replace('_', "+")).filter(|tag| is_stable(tag)).collect();
        versions.sort_by(|a, b| newest_first(a, b));
        versions.truncate(MAX_VERSIONS);
        let newest = versions.first().ok_or("It has no version that is not a test version")?.clone();
        let manifest = self.manifest(&newest).await?;
        if !manifest.layers.iter().any(|layer| layer.media_type == CHART_LAYER) {
            return Err("This is an image, not a Helm chart".to_string());
        }
        let note = |name: &str| manifest.annotations.get(&format!("org.opencontainers.image.{name}")).cloned();
        let versions = versions
            .into_iter()
            .map(|version| ChartVersion { created: note("created").filter(|_| version == newest), version, ..Default::default() })
            .collect();
        Ok(vec![Chart { name: self.chart.clone(), about: note("description"), home: note("url"), deprecated: false, versions }])
    }

    async fn download(&mut self, version: &str) -> Result<Vec<u8>, String> {
        let manifest = self.manifest(version).await?;
        let layer = manifest.layers.into_iter().find(|layer| layer.media_type == CHART_LAYER).ok_or("This is an image, not a Helm chart")?;
        let response = self.get(&format!("{}/blobs/{}", self.base, layer.digest), "*/*").await?;
        let bytes = body(response, MAX_CHART).await?;
        check_digest(&bytes, &layer.digest)?;
        Ok(bytes)
    }
}

pub async fn look_up(address: &str, login: Option<&Login>) -> Result<Vec<Chart>, String> {
    if address.starts_with("oci://") {
        return Registry::new(address, login)?.look_up().await;
    }
    let mut request = client()?.get(format!("{address}/index.yaml"));
    if let Some(login) = login {
        request = request.basic_auth(&login.username, Some(&login.password));
    }
    let response = accepted(request.send().await.map_err(network)?, login.is_some())?;
    let yaml = body(response, MAX_INDEX).await?;
    // A large list takes a second or two to read.
    tokio::task::spawn_blocking(move || index::read(&yaml)).await.map_err(|e| e.to_string())?
}

/// The chart as a `.tgz`.
pub async fn download(address: &str, login: Option<&Login>, version: &ChartVersion) -> Result<Vec<u8>, String> {
    if address.starts_with("oci://") {
        return Registry::new(address, login)?.download(&version.version).await;
    }
    let url = version.url.as_deref().ok_or("Its source does not say where the chart is")?;
    if let Some(chart) = url.strip_prefix("oci://") {
        // The list of the repository, with the files in a registry: `oci://host/path/chart:1.2.3`.
        let address = chart.rsplit_once(':').filter(|(_, tag)| !tag.contains('/')).map_or(chart, |(address, _)| address);
        return Registry::new(&format!("oci://{address}"), None)?.download(&version.version).await;
    }
    let (url, same) = chart_url(address, url)?;
    let mut request = client()?.get(url);
    if let Some(login) = login.filter(|_| same) {
        request = request.basic_auth(&login.username, Some(&login.password));
    }
    let bytes = body(accepted(request.send().await.map_err(network)?, login.is_some())?, MAX_CHART).await?;
    if let Some(digest) = &version.digest {
        check_digest(&bytes, digest)?;
    }
    Ok(bytes)
}

#[cfg(test)]
#[path = "../../tests/unit/charts/fetch.rs"]
mod tests;
