//! Finds the Compose projects that already run on a server.

use crate::project::model::DiscoveredProject;
use crate::ssh::SshConnection;

/// Finds the Compose projects that already exist on a server.
pub async fn discover(conn: &SshConnection) -> Result<Vec<DiscoveredProject>, String> {
    let find_cmd = r#"find /home /opt /srv /var /root -maxdepth 5 \( -name "docker-compose.yml" -o -name "docker-compose.yaml" -o -name "compose.yml" -o -name "compose.yaml" \) -type f 2>/dev/null || true"#;

    let output = conn.execute(find_cmd).await.map_err(|e| e.to_string())?;

    let mut discovered = Vec::new();

    for line in output.lines() {
        let path = line.trim();
        if path.is_empty() {
            continue;
        }

        let compose_file = std::path::Path::new(path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();

        let deploy_path = std::path::Path::new(path)
            .parent()
            .unwrap_or(std::path::Path::new("/"))
            .to_string_lossy()
            .to_string();

        let name = std::path::Path::new(&deploy_path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();

        let cat_cmd = format!(
            "grep -E '^  [a-zA-Z]' {} 2>/dev/null | sed 's/:.*//' | tr -d ' ' || true",
            path
        );
        let services_output = conn.execute(&cat_cmd).await.unwrap_or_default();
        let services: Vec<String> = services_output
            .lines()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        discovered.push(DiscoveredProject {
            name: if name.is_empty() {
                "unknown".to_string()
            } else {
                name
            },
            deploy_path,
            compose_file,
            services,
        });
    }

    Ok(discovered)
}
