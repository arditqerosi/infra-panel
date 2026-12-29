//! Every object that the app makes for copies. What keeps a copy away from production is here:
//! its role, its quotas and its network rules.

use super::{COPY_ROLE, HOME, IMAGE_GATE, IMAGE_TOOLS, LOGIN, OF, PREVIEW, STEPS, STEPS_ACCOUNT, STEPS_LABEL};
use crate::cluster::sharing::limits::POD_SECURITY;
use crate::cluster::sharing::MANAGER;
use crate::profile::model::{OpenPath, PreviewLimits, Previews, Step};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// What a container gets that names no memory. Without it the quota would refuse the container.
const MEMORY_DEFAULT: &str = "256Mi";
/// MiB, on top of what the programs of a copy may use.
pub const STEPS_MEMORY: i64 = 256;
/// A copy that fills the disk of a server would push other programs off it.
const DISK_DEFAULT: &str = "2Gi";
const DISK_MOST: &str = "4Gi";
/// Processor time that a copy may reserve. More is used only when nobody else wants it.
const CPU_RESERVED: &str = "1";
const NOT_PUBLIC: [&str; 5] = ["10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "100.64.0.0/10", "169.254.0.0/16"];
const STEPS_SECONDS: i64 = 60 * 60;
const SECRET: &str = "preview";
const CERTIFICATE: &str = "preview-tls";
pub const ADDRESSES_RULE: &str = "infra-panel-preview-addresses";
pub const NO_INDEX: &str = "noindex";
pub const TO_HTTPS: &str = "https";
pub const MIDDLEWARES: &str = "traefik.ingress.kubernetes.io/router.middlewares";
const ENTRY: &str = "traefik.ingress.kubernetes.io/router.entrypoints";
pub const CHECK: &str = "/check/";

/// Kubernetes counts in mebibytes, the person in GB.
pub fn mebibytes(gb: f64) -> i64 {
    (gb * 1024.0).round() as i64
}

/// What the steps and programs of a copy may do in its own namespace. The same rules are in
/// deploy/panel-rbac.yaml. Missing on purpose: addresses, network rules, middlewares, certificates
/// and rights, with which a copy could take visitors of production or lift its own limits.
pub fn role() -> Value {
    let all = ["get", "list", "watch", "create", "update", "patch", "delete"];
    let look = ["get", "list", "watch"];
    json!({
        "apiVersion": "rbac.authorization.k8s.io/v1", "kind": "ClusterRole",
        "metadata": { "name": COPY_ROLE },
        "rules": [
            { "apiGroups": [""], "resources": ["configmaps", "secrets", "services", "persistentvolumeclaims", "pods", "serviceaccounts"], "verbs": all },
            { "apiGroups": [""], "resources": ["pods/exec", "pods/portforward"], "verbs": ["get", "create"] },
            { "apiGroups": [""], "resources": ["pods/log", "events", "namespaces", "resourcequotas", "limitranges"], "verbs": look },
            { "apiGroups": ["apps"], "resources": ["deployments", "statefulsets", "daemonsets", "deployments/scale", "statefulsets/scale"], "verbs": all },
            { "apiGroups": ["apps"], "resources": ["replicasets"], "verbs": look },
            { "apiGroups": ["batch"], "resources": ["jobs", "cronjobs"], "verbs": all },
            { "apiGroups": ["policy"], "resources": ["poddisruptionbudgets"], "verbs": all },
            { "apiGroups": ["autoscaling"], "resources": ["horizontalpodautoscalers"], "verbs": all },
        ],
    })
}

/// A copy that is being made.
pub struct NewCopy<'a> {
    pub namespace: &'a str,
    pub name: &'a str,
    pub project: &'a str,
    pub host: &'a str,
    pub version: &'a str,
    pub password: &'a str,
    pub spec: &'a Previews,
    pub place: &'a Place,
    /// `user`, `token` for private images.
    pub registry: Option<(String, String)>,
    /// The only registries that the token is for.
    pub registries: &'a BTreeSet<String>,
}

/// What is the same for all copies of a cluster.
#[derive(Debug, Clone, Default)]
pub struct Place {
    pub traefik: String,
    /// `None` = the usual one of the cluster.
    pub class: Option<String>,
    /// Address and port at which the steps reach the cluster.
    pub api: Vec<(String, u16)>,
    /// Every pod gets this priority when it names none.
    pub usual_priority: Option<String>,
    /// Let's Encrypt makes a certificate for each copy.
    pub own_certificate: bool,
    /// Where the login page answers. No copy may reach it: that proves the network rules.
    pub gate: String,
    /// The servers themselves. Rented ones often have a public address.
    pub servers: BTreeSet<String>,
}

fn limits(copy: &NewCopy, limits: &PreviewLimits) -> [Value; 3] {
    let mut hard = BTreeMap::from([
        ("limits.memory", format!("{}Mi", mebibytes(limits.memory) + STEPS_MEMORY)),
        ("requests.cpu", CPU_RESERVED.to_string()),
        ("requests.storage", format!("{}Mi", mebibytes(limits.storage))),
    ]);
    // For its steps, which run while its programs do.
    hard.insert("pods", (limits.pods + 1).to_string());
    // Both would open a port on the servers, past the password.
    hard.insert("services.loadbalancers", "0".to_string());
    hard.insert("services.nodeports", "0".to_string());
    // A pod with a priority could push production off a full server.
    let scope = match &copy.place.usual_priority {
        Some(usual) => json!({ "scopeName": "PriorityClass", "operator": "NotIn", "values": [usual] }),
        None => json!({ "scopeName": "PriorityClass", "operator": "Exists" }),
    };
    let quota = |name: &str, spec: Value| json!({ "apiVersion": "v1", "kind": "ResourceQuota", "metadata": { "name": name, "namespace": copy.namespace }, "spec": spec });
    [
        quota("preview", json!({ "hard": hard })),
        quota("no-priority", json!({ "hard": { "pods": "0" }, "scopeSelector": { "matchExpressions": [scope] } })),
        json!({
            "apiVersion": "v1", "kind": "LimitRange",
            "metadata": { "name": "preview", "namespace": copy.namespace },
            "spec": { "limits": [{
                "type": "Container",
                "default": { "memory": MEMORY_DEFAULT, "ephemeral-storage": DISK_DEFAULT },
                "defaultRequest": { "memory": "64Mi", "cpu": "10m", "ephemeral-storage": "50Mi" },
                "max": { "ephemeral-storage": DISK_MOST },
            }] },
        }),
    ]
}

fn network(copy: &NewCopy) -> [Value; 2] {
    let policy = |name: &str, spec: Value| json!({ "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy", "metadata": { "name": name, "namespace": copy.namespace }, "spec": spec });
    let pods = |namespace: &str, key: &str, value: &str| json!({ "namespaceSelector": { "matchLabels": { "kubernetes.io/metadata.name": namespace } }, "podSelector": { "matchLabels": { key: value } } });
    let itself = json!({ "podSelector": {} });
    let closed: Vec<String> = NOT_PUBLIC.iter().map(|range| range.to_string()).chain(copy.place.servers.iter().map(|ip| format!("{ip}/32"))).collect();
    let usual = json!({
        "podSelector": {},
        "policyTypes": ["Ingress", "Egress"],
        "ingress": [{ "from": [itself, pods(&copy.place.traefik, "app.kubernetes.io/name", "traefik")] }],
        "egress": [
            { "to": [itself] },
            { "to": [pods("kube-system", "k8s-app", "kube-dns")], "ports": [{ "port": 53, "protocol": "UDP" }, { "port": 53, "protocol": "TCP" }] },
            { "to": [{ "ipBlock": { "cidr": "0.0.0.0/0", "except": closed } }] },
        ],
    });
    let to = |(address, port): &(String, u16)| json!({ "to": [{ "ipBlock": { "cidr": format!("{address}/32") } }], "ports": [{ "port": port, "protocol": "TCP" }] });
    let steps = json!({
        "podSelector": { "matchLabels": { STEPS_LABEL: "true" } },
        "policyTypes": ["Egress"],
        "egress": copy.place.api.iter().map(to).collect::<Vec<_>>(),
    });
    [policy("preview", usual), policy("preview-steps", steps)]
}

fn account(copy: &NewCopy) -> Vec<Value> {
    let namespace = copy.namespace;
    let mut all = vec![
        json!({ "apiVersion": "v1", "kind": "ServiceAccount", "metadata": { "name": STEPS_ACCOUNT, "namespace": namespace } }),
        json!({
            "apiVersion": "rbac.authorization.k8s.io/v1", "kind": "RoleBinding",
            "metadata": { "name": STEPS_ACCOUNT, "namespace": namespace },
            "roleRef": { "apiGroup": "rbac.authorization.k8s.io", "kind": "ClusterRole", "name": COPY_ROLE },
            "subjects": [{ "kind": "ServiceAccount", "name": STEPS_ACCOUNT, "namespace": namespace }],
        }),
    ];
    if let (Some(name), Some((user, token))) = (&copy.spec.image_secret, &copy.registry) {
        let hosts: BTreeSet<String> = copy.registries.iter().map(|host| login_host(host)).collect();
        let login = json!({ "username": user, "password": token, "auth": STANDARD.encode(format!("{user}:{token}")) });
        let logins: BTreeMap<String, Value> = hosts.into_iter().map(|host| (host, login.clone())).collect();
        all.push(json!({
            "apiVersion": "v1", "kind": "Secret", "type": "kubernetes.io/dockerconfigjson",
            "metadata": { "name": name, "namespace": namespace },
            "stringData": { ".dockerconfigjson": json!({ "auths": logins }).to_string() },
        }));
        // So that a program needs no line for it in its files.
        all.push(json!({ "apiVersion": "v1", "kind": "ServiceAccount", "metadata": { "name": "default", "namespace": namespace }, "imagePullSecrets": [{ "name": name }] }));
    }
    all
}

fn login_host(registry: &str) -> String {
    match registry {
        "registry-1.docker.io" => "https://index.docker.io/v1/".to_string(),
        host => host.to_string(),
    }
}

/// `externalIPs` of a Service takes an address on every server, also one of production. No quota
/// counts them, so the cluster refuses them in copies. The same rule is in deploy/panel-rbac.yaml.
pub fn addresses_rule() -> [Value; 2] {
    let of = |kind: &str, spec: Value| json!({ "apiVersion": "admissionregistration.k8s.io/v1", "kind": kind, "metadata": { "name": ADDRESSES_RULE }, "spec": spec });
    [
        of("ValidatingAdmissionPolicy", json!({
            "failurePolicy": "Fail",
            "matchConstraints": { "resourceRules": [{ "apiGroups": [""], "apiVersions": ["v1"], "operations": ["CREATE", "UPDATE"], "resources": ["services"] }] },
            "validations": [{ "expression": "!has(object.spec.externalIPs) || size(object.spec.externalIPs) == 0", "message": "A copy may not take addresses of the servers (externalIPs)" }],
        })),
        of("ValidatingAdmissionPolicyBinding", json!({
            "policyName": ADDRESSES_RULE,
            "validationActions": ["Deny"],
            "matchResources": { "namespaceSelector": { "matchLabels": { PREVIEW: "true" } } },
        })),
    ]
}

/// The password is in the namespace of the login page, where the copy cannot read it.
pub fn password_rule(namespace: &str, project: &str, password: &str) -> Value {
    json!({
        "apiVersion": "traefik.io/v1alpha1", "kind": "Middleware",
        "metadata": { "name": namespace, "namespace": HOME, "labels": { PREVIEW: "true", OF: project } },
        "spec": { "forwardAuth": { "address": format!("http://{LOGIN}.{HOME}.svc.cluster.local{CHECK}{password}"), "maxResponseBodySize": 65536 } },
    })
}

pub fn password_in(rule: &Value) -> Option<String> {
    let (_, password) = rule.pointer("/spec/forwardAuth/address")?.as_str()?.split_once(CHECK)?;
    Some(password.to_string())
}

fn address(copy: &NewCopy) -> [Value; 2] {
    let paths: Vec<Value> = copy.spec.open.iter().map(|OpenPath { path, service, port }| {
        json!({ "path": path, "pathType": "Prefix", "backend": { "service": { "name": service, "port": { "number": port } } } })
    }).collect();
    let ingress = |name: &str, annotations: Value, tls: Option<Value>| {
        let mut spec = json!({ "rules": [{ "host": copy.host, "http": { "paths": paths } }] });
        if let Some(class) = &copy.place.class {
            spec["ingressClassName"] = json!(class);
        }
        if let Some(tls) = tls {
            spec["tls"] = json!([tls]);
        }
        json!({ "apiVersion": "networking.k8s.io/v1", "kind": "Ingress", "metadata": { "name": name, "namespace": copy.namespace, "annotations": annotations }, "spec": spec })
    };
    let rule = |name: &str| format!("{HOME}-{name}@kubernetescrd");
    let mut annotations = json!({ MIDDLEWARES: format!("{},{}", rule(copy.namespace), rule(NO_INDEX)) });
    let mut tls = json!({ "hosts": [copy.host] });
    if copy.place.own_certificate {
        annotations["cert-manager.io/cluster-issuer"] = json!(HOME);
        tls["secretName"] = json!(CERTIFICATE);
    }
    [
        ingress("preview", annotations, Some(tls)),
        // The password must not travel over plain HTTP.
        ingress("preview-http", json!({ MIDDLEWARES: rule(TO_HTTPS), ENTRY: "web" }), None),
    ]
}

/// Without the namespace, the Secret and the pod with the steps. The protection comes first.
pub fn of_copy(copy: &NewCopy) -> Vec<Value> {
    let mut all: Vec<Value> = limits(copy, &copy.spec.limits).into();
    all.extend(network(copy));
    all.push(password_rule(copy.namespace, copy.project, copy.password));
    all.extend(address(copy));
    all.extend(account(copy));
    all
}

/// Made once: a database keeps the password that it was made with.
pub fn secret(namespace: &str, random: &str) -> Value {
    json!({ "apiVersion": "v1", "kind": "Secret", "metadata": { "name": SECRET, "namespace": namespace }, "stringData": { "secret": random } })
}

/// First the network rules: they need a moment for a new pod, and a cluster without them must not
/// run a step. Then it waits for the files of the branch.
const PREPARE: &str = r#"tries=0
while curl -s -o /dev/null -m 2 "http://$GATE/"; do
  tries=$((tries + 1))
  if [ $tries -ge 20 ]; then echo "This cluster does not apply network rules, so a copy could reach production. Nothing was run."; exit 1; fi
  sleep 1
done
echo "The network rules work: this copy cannot reach the rest of the cluster."
tries=0
until answer=$(kubectl create --dry-run=server -f /dev/stdin 2>&1 <<'SERVICE'
{"apiVersion":"v1","kind":"Service","metadata":{"name":"preview-check"},"spec":{"externalIPs":["203.0.113.1"],"ports":[{"port":9}]}}
SERVICE
); echo "$answer" | grep -q infra-panel-preview-addresses; do
  tries=$((tries + 1))
  if [ $tries -ge 20 ]; then echo "$answer"; echo "This cluster lets a copy take addresses of its servers. Nothing was run. Set up preview environments again."; exit 1; fi
  sleep 1
done
echo "It cannot take addresses of the servers either."
waited=0
while [ ! -e /work/.arrived ]; do
  waited=$((waited + 1))
  if [ $waited -ge 300 ]; then echo "The files of the branch did not arrive in 5 minutes."; exit 1; fi
  sleep 1
done
echo "The files of the branch are here.""#;

/// One container for each step, one after the other. Kubernetes stops at the first that fails and
/// keeps the logs, also when this app is closed.
pub fn steps_pod(copy: &NewCopy) -> Value {
    let spec = copy.spec;
    let tools = spec.tools.as_deref().unwrap_or(IMAGE_TOOLS);
    let folder = match spec.workdir.as_deref().map(|dir| dir.trim_matches(['.', '/'])).filter(|dir| !dir.is_empty()) {
        Some(_) => format!("/work/repo/{}", spec.workdir.as_deref().unwrap_or_default().trim_start_matches("./")),
        None => "/work/repo".to_string(),
    };
    let container = |name: String, image: &str, folder: &str, command: &str, env: Vec<Value>| {
        json!({
            "name": name, "image": image, "command": ["sh", "-c", command], "workingDir": folder, "env": env,
            "resources": { "limits": { "memory": format!("{STEPS_MEMORY}Mi"), "ephemeral-storage": DISK_MOST }, "requests": { "memory": "64Mi", "ephemeral-storage": "50Mi" } },
            "volumeMounts": [{ "name": "work", "mountPath": "/work" }],
        })
    };
    let env = |step: &Step| {
        let mut all: BTreeMap<&str, String> = spec.env.iter().chain(&step.env).map(|(name, value)| (name.as_str(), value.clone())).collect();
        all.extend([
            ("PREVIEW_NAME", copy.name.to_string()),
            ("PREVIEW_NAMESPACE", copy.namespace.to_string()),
            ("PREVIEW_HOST", copy.host.to_string()),
            ("PREVIEW_VERSION", copy.version.to_string()),
        ]);
        all.remove("PREVIEW_SECRET");
        // Kubernetes would fill in `$(NAME)`.
        let mut list: Vec<Value> = all.into_iter().map(|(name, value)| json!({ "name": name, "value": value.replace("$(", "$$(") })).collect();
        list.push(json!({ "name": "PREVIEW_SECRET", "valueFrom": { "secretKeyRef": { "name": SECRET, "key": "secret" } } }));
        list
    };
    let mut containers = vec![container("prepare".to_string(), IMAGE_TOOLS, "/work", PREPARE, vec![json!({ "name": "GATE", "value": copy.place.gate })])];
    containers.extend(spec.steps.iter().enumerate().map(|(index, step)| container(format!("step-{index}"), tools, &folder, &step.run.replace("$(", "$$("), env(step))));
    let last = containers.pop();
    let mut pod = json!({
        "apiVersion": "v1", "kind": "Pod",
        "metadata": {
            "name": STEPS, "namespace": copy.namespace, "labels": { STEPS_LABEL: "true" },
            "annotations": { "infra-panel/steps": json!(spec.steps.iter().map(Step::label).collect::<Vec<_>>()).to_string() },
        },
        "spec": {
            "serviceAccountName": STEPS_ACCOUNT, "restartPolicy": "Never", "activeDeadlineSeconds": STEPS_SECONDS,
            "initContainers": containers, "containers": [last],
            "volumes": [{ "name": "work", "emptyDir": { "sizeLimit": DISK_MOST } }],
        },
    });
    if let (Some(name), Some(_)) = (&spec.image_secret, &copy.registry) {
        pod["spec"]["imagePullSecrets"] = json!([{ "name": name }]);
    }
    pod
}

const GATE_RULES: &str = r#"map "$want:$cookie_preview" $open { default 0; "~^([A-Za-z0-9]{16,}):\1$" 1; }
server {
  listen 8080; access_log off; server_tokens off;
  location ~ ^/check/(?<want>[A-Za-z0-9]+)$ {
    add_header X-Robots-Tag "noindex, nofollow" always;
    add_header Cache-Control no-store always;
    error_page 401 /login.html;
    if ($open) { return 204; }
    return 401;
  }
  location = /login.html { internal; root /etc/nginx/conf.d; add_header X-Robots-Tag "noindex, nofollow" always; add_header Cache-Control no-store always; }
  location / { return 404; }
}
"#;

/// In a file of its own: nginx would read a `$` in it as a variable.
const LOGIN_PAGE: &str = r#"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>Preview</title>
<style>body{font:16px system-ui,sans-serif;display:grid;place-items:center;min-height:90vh;margin:0;padding:0 16px}form{display:grid;gap:12px;width:min(320px,100%)}input,button{font:inherit;padding:10px 14px;border-radius:12px;border:1px solid #888}</style>
<form><label for="p">This is a preview. Password:</label><input id="p" type="password" autofocus><button>Open</button><span role="alert"></span></form>
<script>
function has(p){return document.cookie.split("; ").indexOf("preview="+p)>=0}
function go(p){document.cookie="preview="+p+"; path=/; secure; samesite=lax; max-age=604800";location.replace(location.pathname+location.search)}
var link=/^#preview=([A-Za-z0-9]+)$/.exec(location.hash);
if(link&&!has(link[1]))go(link[1]);
else if(/(^|; )preview=/.test(document.cookie))document.querySelector("[role=alert]").textContent="This password does not open this preview.";
document.forms[0].onsubmit=function(e){e.preventDefault();go(encodeURIComponent(document.getElementById("p").value.trim()))};
</script></html>
"#;

pub fn home() -> Value {
    json!({ "apiVersion": "v1", "kind": "Namespace", "metadata": { "name": HOME, "labels": { "app.kubernetes.io/managed-by": MANAGER, POD_SECURITY: "baseline" } } })
}

/// The login page and the rules that all copies share.
pub fn gate() -> Vec<Value> {
    let labels = json!({ "app": LOGIN });
    let meta = |name: &str| json!({ "name": name, "namespace": HOME });
    let middleware = |name: &str, spec: Value| json!({ "apiVersion": "traefik.io/v1alpha1", "kind": "Middleware", "metadata": meta(name), "spec": spec });
    vec![
        json!({ "apiVersion": "v1", "kind": "ConfigMap", "metadata": meta(LOGIN), "data": { "default.conf": GATE_RULES, "login.html": LOGIN_PAGE } }),
        json!({
            "apiVersion": "apps/v1", "kind": "Deployment", "metadata": meta(LOGIN),
            "spec": { "selector": { "matchLabels": labels }, "template": {
                "metadata": { "labels": labels },
                "spec": {
                    "automountServiceAccountToken": false,
                    "containers": [{
                        "name": LOGIN, "image": IMAGE_GATE,
                        "resources": { "requests": { "memory": "16Mi", "cpu": "10m" }, "limits": { "memory": "64Mi" } },
                        "readinessProbe": { "tcpSocket": { "port": 8080 } },
                        "volumeMounts": [{ "name": "rules", "mountPath": "/etc/nginx/conf.d" }],
                    }],
                    "volumes": [{ "name": "rules", "configMap": { "name": LOGIN } }],
                },
            } },
        }),
        json!({ "apiVersion": "v1", "kind": "Service", "metadata": meta(LOGIN), "spec": { "selector": labels, "ports": [{ "port": 80, "targetPort": 8080 }] } }),
        middleware(NO_INDEX, json!({ "headers": { "customResponseHeaders": { "X-Robots-Tag": "noindex, nofollow" } } })),
        middleware(TO_HTTPS, json!({ "redirectScheme": { "scheme": "https", "permanent": false } })),
    ]
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster/previews/objects.rs"]
mod tests;
