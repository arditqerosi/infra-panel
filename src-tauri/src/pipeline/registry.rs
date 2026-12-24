//! Asks a container registry whether an image tag exists (the OCI distribution API, which
//! GHCR, Docker Hub, Harbor, ECR and a plain `registry:2` all speak).

use serde::Serialize;
use std::time::Duration;

const ACCEPT: &str = "application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json";

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ImageCheck {
    pub image: String,
    pub tag: String,
    pub present: bool,
    pub error: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct ImageRef {
    pub scheme: &'static str,
    pub host: String,
    pub repository: String,
}

/// Splits `ghcr.io/acme/app` into registry and repository, the way `docker pull` reads it.
pub fn parse_image(image: &str) -> ImageRef {
    let image = image.split('@').next().unwrap_or(image);
    let (first, rest) = image.split_once('/').unwrap_or(("", image));
    let is_host = first.contains('.') || first.contains(':') || first == "localhost";
    if !is_host {
        let repository = if image.contains('/') {
            image.to_string()
        } else {
            format!("library/{image}")
        };
        return ImageRef {
            scheme: "https",
            host: "registry-1.docker.io".to_string(),
            repository,
        };
    }
    let local = first.starts_with("localhost") || first.starts_with("127.0.0.1");
    ImageRef {
        scheme: if local { "http" } else { "https" },
        host: first.to_string(),
        repository: rest.to_string(),
    }
}

/// `Bearer realm="…",service="…",scope="…"` → the token endpoint to call.
pub fn token_url(challenge: &str) -> Option<String> {
    let rest = challenge.strip_prefix("Bearer ").or_else(|| challenge.strip_prefix("bearer "))?;
    let mut realm = None;
    let mut params = Vec::new();
    for part in rest.split(',') {
        let (key, value) = part.trim().split_once('=')?;
        let value = value.trim_matches('"');
        match key {
            "realm" => realm = Some(value.to_string()),
            "service" | "scope" => params.push(format!("{key}={}", crate::k8s::http::encode(value))),
            _ => {}
        }
    }
    Some(format!("{}?{}", realm?, params.join("&")))
}

async fn manifest_exists(
    http: &reqwest::Client,
    image: &ImageRef,
    tag: &str,
    credentials: Option<&(String, String)>,
) -> Result<bool, String> {
    let url = format!("{}://{}/v2/{}/manifests/{tag}", image.scheme, image.host, image.repository);
    let request = |token: Option<&str>| {
        let mut request = http.head(&url).header("Accept", ACCEPT);
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        request
    };

    let mut response = request(None).send().await.map_err(|e| e.to_string())?;
    if response.status() == 401 {
        let challenge = response
            .headers()
            .get("www-authenticate")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_string();
        let token_url = token_url(&challenge).ok_or("The registry asks for a sign-in this panel does not know")?;
        let mut token_request = http.get(&token_url);
        if let Some((user, password)) = credentials {
            token_request = token_request.basic_auth(user, Some(password));
        }
        let token_response = token_request.send().await.map_err(|e| e.to_string())?;
        // GHCR answers the same for a private image and for one that does not exist.
        if credentials.is_none() && matches!(token_response.status().as_u16(), 401 | 403) {
            return Err("Private or not there: set a registry token to find out".to_string());
        }
        if !token_response.status().is_success() {
            return Err(format!("The registry refused the sign-in ({})", token_response.status()));
        }
        let body: serde_json::Value = token_response.json().await.map_err(|e| e.to_string())?;
        let token = body["token"]
            .as_str()
            .or_else(|| body["access_token"].as_str())
            .ok_or("The registry gave no token")?;
        response = request(Some(token)).send().await.map_err(|e| e.to_string())?;
    }

    match response.status().as_u16() {
        200 => Ok(true),
        404 => Ok(false),
        401 | 403 => Err("Not allowed to read this image (registry token missing or without access)".to_string()),
        other => Err(format!("The registry answered {other}")),
    }
}

pub async fn check(images: &[String], tag: &str, credentials: Option<(String, String)>) -> Vec<ImageCheck> {
    let http = match reqwest::Client::builder().timeout(Duration::from_secs(15)).build() {
        Ok(http) => http,
        Err(e) => {
            return images
                .iter()
                .map(|image| ImageCheck {
                    image: image.clone(),
                    tag: tag.to_string(),
                    present: false,
                    error: Some(e.to_string()),
                })
                .collect()
        }
    };
    let checks = images.iter().map(|image| {
        let http = http.clone();
        let credentials = credentials.clone();
        async move {
            let result = manifest_exists(&http, &parse_image(image), tag, credentials.as_ref()).await;
            ImageCheck {
                image: image.clone(),
                tag: tag.to_string(),
                present: result == Ok(true),
                error: result.err(),
            }
        }
    });
    futures::future::join_all(checks).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_image_names_like_docker_does() {
        assert_eq!(
            parse_image("ghcr.io/acme/platform/gateway"),
            ImageRef { scheme: "https", host: "ghcr.io".into(), repository: "acme/platform/gateway".into() }
        );
        assert_eq!(parse_image("postgres").repository, "library/postgres");
        assert_eq!(parse_image("grafana/grafana").host, "registry-1.docker.io");
        assert_eq!(
            parse_image("localhost:5000/platform/gateway"),
            ImageRef { scheme: "http", host: "localhost:5000".into(), repository: "platform/gateway".into() }
        );
    }

    #[test]
    fn builds_the_token_request_from_the_challenge() {
        assert_eq!(
            token_url(r#"Bearer realm="https://ghcr.io/token",service="ghcr.io",scope="repository:acme/app:pull""#).unwrap(),
            "https://ghcr.io/token?service=ghcr.io&scope=repository%3Aacme%2Fapp%3Apull"
        );
        assert_eq!(token_url("Basic realm=\"x\""), None);
    }
}
