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
