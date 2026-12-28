//! Lines for the manifests in the project's repository. The app does not change a workload
//! itself: the next deploy would undo it.

use super::apps::{App, Scaler};
use std::collections::BTreeMap;

/// Without `nodeTaintsPolicy` the dead server would still count as an empty one, and the rule
/// would keep the missing copy from starting on the others. `matchLabelKeys` does the same for
/// the old copies during a rollout.
fn spread(selector: &BTreeMap<String, String>, deployment: bool, indent: &str) -> String {
    let mut text = [
        "topologySpreadConstraints:",
        "  - maxSkew: 1",
        "    topologyKey: kubernetes.io/hostname",
        "    whenUnsatisfiable: DoNotSchedule",
        "    nodeTaintsPolicy: Honor",
    ]
    .join("\n");
    if deployment {
        text += "\n    matchLabelKeys: [pod-template-hash]";
    }
    text += "\n    labelSelector:\n      matchLabels:";
    for (key, value) in selector {
        text += &format!("\n        {key}: {}", serde_json::to_string(value).unwrap_or_default());
    }
    text.lines().map(|line| format!("{indent}{line}\n")).collect()
}

/// More copies, kept on different servers.
pub fn copies(app: &App, more: bool) -> Option<String> {
    if !matches!(app.kind.as_str(), "Deployment" | "StatefulSet") || app.selector.is_empty() {
        return None;
    }
    let mut text = format!("# {} {}\n", app.kind, app.title());
    let replicas = match &app.scaler {
        _ if !more => "",
        Some(Scaler::Hpa(name)) => {
            text += &format!("# And in the HorizontalPodAutoscaler {name}: minReplicas: 2\n");
            ""
        }
        Some(Scaler::Keda(name)) => {
            text += &format!("# And in the ScaledObject {name}: minReplicaCount: 2\n");
            ""
        }
        None => "  replicas: 2\n",
    };
    Some(format!("{text}spec:\n{replicas}  template:\n    spec:\n{}", spread(&app.selector, app.kind == "Deployment", "      ")))
}

/// k3s makes its Traefik from a Helm chart, which is changed by an object of its own.
pub fn traefik() -> String {
    let selector = BTreeMap::from([("app.kubernetes.io/name".to_string(), "traefik".to_string())]);
    format!(
        "# kubectl apply -f this, once. k3s then starts the second copy.\napiVersion: helm.cattle.io/v1\nkind: HelmChartConfig\nmetadata:\n  name: traefik\n  namespace: kube-system\nspec:\n  valuesContent: |-\n    deployment:\n      replicas: 2\n{}",
        spread(&selector, true, "    ")
    )
}

pub fn budget(namespace: &str, name: &str) -> String {
    format!("# PodDisruptionBudget {namespace}/{name}, instead of minAvailable\nspec:\n  maxUnavailable: 1\n")
}

pub fn waits(title: &str) -> String {
    format!("# Cluster {title}\nspec:\n  postgresql:\n    synchronous:\n      method: any\n      number: 1\n")
}
