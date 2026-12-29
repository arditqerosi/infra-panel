//! What a cluster needs once, before it can hold copies: the login page, a certificate, and how
//! much all copies together may use.

use super::{name, objects, GRANT, HOME, LOGIN};
use crate::cluster::sharing::{limits, MANAGER};
use crate::k8s::rights::{explain, list as list_all, within, ANSWER_WITHIN};
use k8s_openapi::api::apps::v1::{DaemonSet, Deployment};
use k8s_openapi::api::core::v1::{ConfigMap, Namespace, Node, PodTemplateSpec, Secret, Service};
use k8s_openapi::api::discovery::v1::EndpointSlice;
use k8s_openapi::api::networking::v1::IngressClass;
use k8s_openapi::api::scheduling::v1::PriorityClass;
use kube::api::{ApiResource, DeleteParams, DynamicObject, GroupVersionKind, ListParams, Patch, PatchParams, PostParams};
use kube::{Api, Client};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

const SETTINGS: &str = "settings";
const FILE: &str = "settings.json";
const WILDCARD: &str = "previews-wildcard";
const DNS_TOKEN: &str = "previews-dns";
pub const LETS_ENCRYPT: &str = "https://acme-v02.api.letsencrypt.org/directory";
const GATE_WITHIN: Duration = Duration::from_secs(60);
const GB: i64 = 1024 * 1024 * 1024;

/// Where the certificate of a copy's address comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Certificate {
    /// Let's Encrypt makes one for each copy.
    Each,
    /// Let's Encrypt makes one for all, through a DNS token for Cloudflare.
    Wildcard,
    /// One for all that is there already, as a Secret.
    Secret,
    /// The one that Traefik made itself. Browsers warn about it.
    None,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// Copies are one part in front of this.
    pub domain: String,
    /// GB, of all copies together.
    pub memory: i64,
    pub copies: i64,
    pub days: i64,
    pub certificate: Certificate,
    /// For `Certificate::Secret`: its name, in the namespace of the certificate list.
    #[serde(default)]
    pub secret: Option<String>,
    /// The certificate was not in Traefik's list before. Only then the app takes it out again.
    #[serde(default)]
    pub added: bool,
}

impl Settings {
    pub fn check(&self) -> Result<(), String> {
        if !name::is_domain(&self.domain) {
            return Err(format!("'{}' is not an address such as preview.example.com", self.domain));
        }
        if !(1..=4096).contains(&self.memory) || !(1..=200).contains(&self.copies) || !(1..=30).contains(&self.days) {
            return Err("Give at least 1 GB, 1 copy and 1 day, and at most 30 days".to_string());
        }
        if self.certificate == Certificate::Secret && self.secret.as_deref().is_none_or(str::is_empty) {
            return Err("Give the name of the Secret with the certificate".to_string());
        }
        Ok(())
    }

    /// The Secret that Traefik's certificate list has to name.
    fn listed(&self) -> Option<&str> {
        match self.certificate {
            Certificate::Wildcard => Some(WILDCARD),
            Certificate::Secret => self.secret.as_deref(),
            Certificate::Each | Certificate::None => None,
        }
    }

    /// The one that the app put there, and may take out.
    fn own_entry(&self) -> Option<&str> {
        self.listed().filter(|_| self.added || self.certificate == Certificate::Wildcard)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Traefik {
    pub namespace: String,
    pub class: Option<String>,
    /// Copies could lead visitors past the network rules, to a Service of production.
    pub external_names: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct State {
    pub ok: bool,
    pub text: String,
}

#[derive(Debug, Serialize)]
pub struct Setup {
    pub settings: Option<Settings>,
    pub traefik: Option<Traefik>,
    /// Where visitors reach the cluster, as far as it knows.
    pub addresses: Vec<String>,
    pub cert_manager: bool,
    /// Where Traefik's certificate list is, when there is one.
    pub store: Option<String>,
    /// `None` while there is no setup.
    pub gate: Option<State>,
    pub certificate: Option<State>,
    /// Bytes of memory that no program has reserved.
    pub free: Option<i64>,
    pub errors: Vec<String>,
}

fn resource(group: &str, version: &str, kind: &str) -> ApiResource {
    ApiResource::from_gvk(&GroupVersionKind::gvk(group, version, kind))
}

fn api_of(client: &Client, group: &str, version: &str, kind: &str, namespace: Option<&str>) -> Api<DynamicObject> {
    let resource = resource(group, version, kind);
    match namespace {
        Some(namespace) => Api::namespaced_with(client.clone(), namespace, &resource),
        None => Api::all_with(client.clone(), &resource),
    }
}

pub(super) fn middlewares(client: &Client) -> Api<DynamicObject> {
    api_of(client, "traefik.io", "v1alpha1", "Middleware", Some(HOME))
}

/// Creates the object, or makes it what `object` says.
pub(super) async fn apply(client: &Client, object: &Value) -> Result<(), String> {
    let text = |pointer: &str| object.pointer(pointer).and_then(Value::as_str).unwrap_or_default();
    let (group, version) = text("/apiVersion").split_once('/').unwrap_or(("", text("/apiVersion")));
    let namespace = object.pointer("/metadata/namespace").and_then(Value::as_str);
    let api = api_of(client, group, version, text("/kind"), namespace);
    let what = format!("set up {} {}", text("/kind"), text("/metadata/name"));
    within(&what, GRANT, api.patch(text("/metadata/name"), &PatchParams::apply(MANAGER).force(), &Patch::Apply(object))).await.map(|_| ())
}

fn gone_is_fine<T>(what: &str, result: kube::Result<T>) -> Result<(), String> {
    match result {
        Err(kube::Error::Api(status)) if status.code == 404 => Ok(()),
        other => other.map(|_| ()).map_err(|e| explain(what, GRANT, e)),
    }
}

pub async fn settings(client: &Client) -> Result<Option<Settings>, String> {
    let map = within("read the settings of preview environments", GRANT, Api::<ConfigMap>::namespaced(client.clone(), HOME).get_opt(SETTINGS)).await?;
    let Some(text) = map.and_then(|map| map.data?.remove(FILE)) else { return Ok(None) };
    serde_json::from_str(&text).map(Some).map_err(|e| format!("The settings of preview environments cannot be read: {e}"))
}

fn allows_external_names(template: &PodTemplateSpec) -> bool {
    let containers = template.spec.iter().flat_map(|spec| &spec.containers);
    containers.flat_map(|c| c.args.iter().flatten()).any(|arg| {
        let arg = arg.to_lowercase();
        arg.contains("allowexternalnameservices") && !arg.ends_with("=false")
    })
}

pub async fn traefik(client: &Client) -> Result<Option<Traefik>, String> {
    let wanted = ListParams::default().labels("app.kubernetes.io/name=traefik");
    let (deployments, sets) = (Api::<Deployment>::all(client.clone()), Api::<DaemonSet>::all(client.clone()));
    let (one, other) = tokio::try_join!(within("list workloads", GRANT, deployments.list(&wanted)), within("list workloads", GRANT, sets.list(&wanted)))?;
    let found = one.items.into_iter().map(|d| (d.metadata.namespace, d.spec.template));
    let mut found = found.chain(other.items.into_iter().map(|d| (d.metadata.namespace, d.spec.template)));
    let Some((Some(namespace), template)) = found.next() else { return Ok(None) };
    let classes = within("list ingress classes", GRANT, Api::<IngressClass>::all(client.clone()).list(&ListParams::default())).await?;
    let class = classes.items.into_iter().find(|c| c.spec.as_ref().and_then(|s| s.controller.as_deref()).is_some_and(|c| c.starts_with("traefik.io/"))).and_then(|c| c.metadata.name);
    Ok(Some(Traefik { namespace, class, external_names: allows_external_names(&template) }))
}

async fn addresses(client: &Client, namespace: &str) -> Result<Vec<String>, String> {
    let wanted = ListParams::default().labels("app.kubernetes.io/name=traefik");
    let services = within("list services", GRANT, Api::<Service>::namespaced(client.clone(), namespace).list(&wanted)).await?;
    let points = services.items.into_iter().filter_map(|s| s.status?.load_balancer?.ingress).flatten();
    Ok(points.filter_map(|p| p.ip.or(p.hostname)).collect())
}

pub async fn has_cert_manager(client: &Client) -> Result<bool, String> {
    match tokio::time::timeout(ANSWER_WITHIN, client.list_api_group_resources("cert-manager.io/v1")).await {
        Ok(Ok(list)) => Ok(list.resources.iter().any(|r| r.kind == "Certificate")),
        Ok(Err(kube::Error::Api(status))) if status.code == 404 => Ok(false),
        Ok(Err(e)) => Err(explain("look for cert-manager", GRANT, e)),
        Err(_) => Err("The cluster did not say whether it has cert-manager".to_string()),
    }
}

/// Traefik reads only one list in the whole cluster, with this name. With two it ignores both.
async fn store(client: &Client) -> Result<Option<DynamicObject>, String> {
    let all = within("list Traefik's certificate lists", GRANT, api_of(client, "traefik.io", "v1alpha1", "TLSStore", None).list(&ListParams::default())).await?;
    let mut found = all.items.into_iter().filter(|s| s.metadata.name.as_deref() == Some("default"));
    match (found.next(), found.next()) {
        (_, Some(_)) => Err("Traefik has two certificate lists (TLSStore default), so it ignores both. Remove one first.".to_string()),
        (one, None) => Ok(one),
    }
}

/// Adds `add` to the list and takes `drop` out. Other certificates stay.
pub fn listed(certificates: &[Value], add: Option<&str>, drop: Option<&str>) -> Vec<Value> {
    let name = |entry: &Value| entry["secretName"].as_str().map(str::to_string);
    let mut list: Vec<Value> = certificates.iter().filter(|entry| name(entry).as_deref() != drop || drop.is_none()).cloned().collect();
    if let Some(add) = add {
        if !list.iter().any(|entry| name(entry).as_deref() == Some(add)) {
            list.push(json!({ "secretName": add }));
        }
    }
    list
}

fn entries(store: &DynamicObject) -> Vec<Value> {
    store.data.pointer("/spec/certificates").and_then(Value::as_array).cloned().unwrap_or_default()
}

/// Whether the entry of `wanted` is one of this app: it is new, or it was added earlier.
pub fn adds(list: &[Value], wanted: &Settings, before: Option<&Settings>) -> bool {
    let Some(name) = wanted.listed() else { return false };
    wanted.certificate == Certificate::Wildcard || before.and_then(Settings::own_entry) == Some(name) || !list.iter().any(|entry| entry["secretName"] == name)
}

async fn change_store(client: &Client, add: Option<&str>, drop: Option<&str>) -> Result<(), String> {
    let Some(mut there) = store(client).await? else {
        return match add {
            Some(add) => {
                let new = json!({ "apiVersion": "traefik.io/v1alpha1", "kind": "TLSStore", "metadata": { "name": "default", "namespace": HOME }, "spec": { "certificates": [{ "secretName": add }] } });
                apply(client, &new).await
            }
            None => Ok(()),
        };
    };
    let before = entries(&there);
    let after = listed(&before, add, drop);
    if after == before {
        return Ok(());
    }
    let namespace = there.metadata.namespace.clone().unwrap_or_default();
    there.data["spec"]["certificates"] = json!(after);
    // With its version: when somebody changed it in between, this is refused.
    let api = api_of(client, "traefik.io", "v1alpha1", "TLSStore", Some(&namespace));
    within("change Traefik's certificate list", GRANT, api.replace("default", &PostParams::default(), &there)).await.map(|_| ())
}

fn condition(object: &DynamicObject) -> State {
    let ready = object.data.pointer("/status/conditions").and_then(Value::as_array).and_then(|all| all.iter().find(|c| c["type"] == "Ready").cloned());
    match ready {
        Some(ready) if ready["status"] == "True" => {
            let until = object.data.pointer("/status/notAfter").and_then(Value::as_str).unwrap_or_default();
            State { ok: true, text: format!("Valid until {}, renewed by itself", until.get(..10).unwrap_or("?")) }
        }
        Some(ready) => State { ok: false, text: ready["message"].as_str().unwrap_or("Not ready yet").to_string() },
        None => State { ok: false, text: "cert-manager has not looked at it yet".to_string() },
    }
}

async fn certificate(client: &Client, settings: &Settings, store: Option<&str>) -> Result<State, String> {
    let place = store.unwrap_or(HOME);
    Ok(match settings.certificate {
        Certificate::Each => {
            let issuer = within("read the certificate issuer", GRANT, api_of(client, "cert-manager.io", "v1", "ClusterIssuer", None).get_opt(HOME)).await?;
            match issuer.as_ref().map(condition) {
                Some(state) if state.ok => State { ok: true, text: "Each copy gets its own from Let's Encrypt".to_string() },
                Some(state) => state,
                None => State { ok: false, text: "The issuer is missing. Set up again.".to_string() },
            }
        }
        Certificate::Wildcard => {
            let there = within("read the certificate", GRANT, api_of(client, "cert-manager.io", "v1", "Certificate", Some(place)).get_opt(WILDCARD)).await?;
            there.as_ref().map(condition).unwrap_or(State { ok: false, text: "The certificate is missing. Set up again.".to_string() })
        }
        Certificate::Secret => State { ok: store.is_some(), text: format!("The Secret {} in {place}. The app does not renew it.", settings.secret.as_deref().unwrap_or_default()) },
        Certificate::None => State { ok: false, text: "None: browsers warn before they open a copy".to_string() },
    })
}

async fn gate(client: &Client) -> Result<State, String> {
    let there = within("read the login page", GRANT, Api::<Deployment>::namespaced(client.clone(), HOME).get_opt(LOGIN)).await?;
    let ready = there.and_then(|d| d.status?.ready_replicas).unwrap_or(0) > 0;
    Ok(State { ok: ready, text: if ready { "Asks for the password of a copy" } else { "Does not run, so no copy can be opened" }.to_string() })
}

pub async fn look(client: &Client) -> Result<Setup, String> {
    let settings = settings(client).await?;
    let traefik = traefik(client).await?;
    let mut errors = Vec::new();
    let mut or_tell = |error: String| errors.push(error);
    let addresses = match &traefik {
        Some(traefik) => addresses(client, &traefik.namespace).await.unwrap_or_else(|e| { or_tell(e); Vec::new() }),
        None => Vec::new(),
    };
    let store = match &traefik {
        Some(_) => store(client).await.unwrap_or_else(|e| { or_tell(e); None }).and_then(|s| s.metadata.namespace),
        None => None,
    };
    let (mut gate_state, mut certificate_state) = (None, None);
    if let Some(settings) = &settings {
        gate_state = gate(client).await.map_err(&mut or_tell).ok();
        certificate_state = certificate(client, settings, store.as_deref()).await.map_err(&mut or_tell).ok();
    }
    let cert_manager = has_cert_manager(client).await.unwrap_or_else(|e| { or_tell(e); false });
    let free = limits::read(client).await.map_err(&mut or_tell).ok().as_ref().and_then(limits::capacity).map(|c| c.total - c.kept);
    Ok(Setup { settings, addresses, cert_manager, store, gate: gate_state, certificate: certificate_state, free, traefik, errors })
}

async fn ensure_home(client: &Client) -> Result<(), String> {
    let there = within("read the namespace previews", GRANT, Api::<Namespace>::all(client.clone()).get_opt(HOME)).await?;
    if there.is_some_and(|n| n.metadata.labels.unwrap_or_default().get("app.kubernetes.io/managed-by").map(String::as_str) != Some(MANAGER)) {
        return Err(format!("There is a namespace {HOME} already that this app did not make. It needs this name for itself."));
    }
    apply(client, &objects::home()).await
}

/// The role of copies, and the rule about addresses. The app's own limited account may not make
/// them: there they come with its file.
async fn ensure_rules(client: &Client) -> Result<(), String> {
    for object in [objects::role()].into_iter().chain(objects::addresses_rule()) {
        let kind = object["kind"].as_str().unwrap_or_default();
        let name = object["metadata"]["name"].as_str().unwrap_or_default();
        let group = object["apiVersion"].as_str().and_then(|v| v.split_once('/')).map_or("", |(group, _)| group);
        let api = api_of(client, group, "v1", kind, None);
        match api.patch(name, &PatchParams::apply(MANAGER).force(), &Patch::Apply(&object)).await {
            Ok(_) => {}
            Err(kube::Error::Api(status)) if status.code == 403 => {
                let there = within("read the rules for copies", GRANT, api.get_opt(name)).await?;
                there.ok_or_else(|| format!("The {kind} {name} is missing: apply deploy/panel-rbac.yaml again."))?;
            }
            Err(kube::Error::Api(status)) if status.code == 404 => return Err("Preview environments need Kubernetes 1.30 or newer".to_string()),
            Err(e) => return Err(format!("Could not set up the {kind} {name}: {e}")),
        }
    }
    Ok(())
}

/// The token can change the whole domain, so it goes as soon as it is not needed.
async fn forget_wildcard(client: &Client, place: &str) -> Result<(), String> {
    let delete = DeleteParams::default();
    if has_cert_manager(client).await? {
        gone_is_fine("remove the certificate", api_of(client, "cert-manager.io", "v1", "Certificate", Some(place)).delete(WILDCARD, &delete).await)?;
        gone_is_fine("remove the issuer", api_of(client, "cert-manager.io", "v1", "Issuer", Some(place)).delete(HOME, &delete).await)?;
    }
    let secrets: Api<Secret> = Api::namespaced(client.clone(), place);
    for name in [DNS_TOKEN, WILDCARD] {
        gone_is_fine("remove the DNS token and the certificate", secrets.delete(name, &delete).await)?;
    }
    Ok(())
}

fn solver(class: Option<&str>) -> Value {
    // Its usual NodePort would open a port on the servers, and the quota of a copy refuses it.
    let mut ingress = json!({ "serviceType": "ClusterIP" });
    if let Some(class) = class {
        ingress["ingressClassName"] = json!(class);
    }
    json!([{ "http01": { "ingress": ingress } }])
}

fn issuer(kind: &str, namespace: Option<&str>, acme: &str, solvers: Value) -> Value {
    let mut metadata = json!({ "name": HOME });
    if let Some(namespace) = namespace {
        metadata["namespace"] = json!(namespace);
    }
    json!({
        "apiVersion": "cert-manager.io/v1", "kind": kind, "metadata": metadata,
        "spec": { "acme": { "server": acme, "privateKeySecretRef": { "name": "previews-account" }, "solvers": solvers } },
    })
}

/// `token`: for Cloudflare. Empty = the one that is saved in the cluster.
pub async fn set_up(client: &Client, settings: &Settings, token: &str, acme: &str) -> Result<(), String> {
    settings.check()?;
    let traefik = traefik(client).await?.ok_or("Preview environments need Traefik in the cluster. k3s brings it; elsewhere install it from Packages.")?;
    if traefik.external_names {
        return Err("Traefik allows Services that point to another name (allowExternalNameServices). A copy could use one to show a program of production. Switch it off first.".to_string());
    }
    if matches!(settings.certificate, Certificate::Each | Certificate::Wildcard) && !has_cert_manager(client).await? {
        return Err("Certificates from Let's Encrypt need cert-manager. Install it from Packages first.".to_string());
    }
    let before = self::settings(client).await?;
    let list = store(client).await?;
    let added = adds(&list.as_ref().map(entries).unwrap_or_default(), settings, before.as_ref());
    let place = list.and_then(|s| s.metadata.namespace).unwrap_or_else(|| HOME.to_string());
    ensure_home(client).await?;
    ensure_rules(client).await?;
    for object in objects::gate() {
        apply(client, &object).await?;
    }
    let secrets: Api<Secret> = Api::namespaced(client.clone(), &place);
    match settings.certificate {
        Certificate::Each => apply(client, &issuer("ClusterIssuer", None, acme, solver(traefik.class.as_deref()))).await?,
        Certificate::Wildcard => {
            if !token.trim().is_empty() {
                apply(client, &json!({ "apiVersion": "v1", "kind": "Secret", "metadata": { "name": DNS_TOKEN, "namespace": place }, "stringData": { "token": token.trim() } })).await?;
            } else if within("look for the DNS token", GRANT, secrets.get_metadata_opt(DNS_TOKEN)).await?.is_none() {
                return Err("Give the Cloudflare token".to_string());
            }
            let dns = json!([{ "dns01": { "cloudflare": { "apiTokenSecretRef": { "name": DNS_TOKEN, "key": "token" } } } }]);
            apply(client, &issuer("Issuer", Some(&place), acme, dns)).await?;
            apply(client, &json!({
                "apiVersion": "cert-manager.io/v1", "kind": "Certificate", "metadata": { "name": WILDCARD, "namespace": place },
                "spec": { "secretName": WILDCARD, "dnsNames": [format!("*.{}", settings.domain)], "issuerRef": { "name": HOME, "kind": "Issuer" } },
            })).await?;
        }
        Certificate::Secret => {
            let name = settings.secret.as_deref().unwrap_or_default();
            if within("look for the certificate", GRANT, secrets.get_metadata_opt(name)).await?.is_none() {
                return Err(format!("There is no Secret {name} in the namespace {place}, where Traefik's certificate list is"));
            }
        }
        Certificate::None => {}
    }
    let old = before.as_ref().and_then(Settings::own_entry).filter(|old| Some(*old) != settings.listed());
    change_store(client, settings.listed(), old).await?;
    if settings.certificate != Certificate::Wildcard {
        forget_wildcard(client, &place).await?;
    }
    let text = serde_json::to_string(&Settings { added, ..settings.clone() }).map_err(|e| e.to_string())?;
    apply(client, &json!({ "apiVersion": "v1", "kind": "ConfigMap", "metadata": { "name": SETTINGS, "namespace": HOME }, "data": { FILE: text } })).await
}

/// Takes everything back that `set_up` made. The caller has checked that no copy is left.
pub async fn take_back(client: &Client) -> Result<(), String> {
    let there = within("read the namespace previews", GRANT, Api::<Namespace>::all(client.clone()).get_opt(HOME)).await?;
    let Some(home) = there else { return Ok(()) };
    if home.metadata.labels.as_ref().and_then(|l| l.get("app.kubernetes.io/managed-by")).map(String::as_str) != Some(MANAGER) {
        return Err(format!("This app did not make the namespace {HOME}, so it does not delete it"));
    }
    let settings = settings(client).await?;
    let place = store(client).await?.and_then(|s| s.metadata.namespace).unwrap_or_else(|| HOME.to_string());
    change_store(client, None, settings.as_ref().and_then(Settings::own_entry)).await?;
    // The list goes with the namespace, and with it certificates that others added.
    if place == HOME && store(client).await?.is_some_and(|list| !entries(&list).is_empty()) {
        return Err(format!("Traefik's certificate list (TLSStore default) is in the namespace {HOME} and has certificates that this app did not add. Move it to another namespace first."));
    }
    if has_cert_manager(client).await? {
        gone_is_fine("remove the issuer", api_of(client, "cert-manager.io", "v1", "ClusterIssuer", None).delete(HOME, &DeleteParams::default()).await)?;
    }
    forget_wildcard(client, &place).await?;
    gone_is_fine("delete the namespace previews", Api::<Namespace>::all(client.clone()).delete(HOME, &DeleteParams::default()).await)
}

/// A login page that is down does not answer a copy either, and that would look like network rules.
pub async fn wait_for_gate(client: &Client) -> Result<(), String> {
    let start = tokio::time::Instant::now();
    while !gate(client).await?.ok {
        if start.elapsed() > GATE_WITHIN {
            return Err("The login page of copies does not run, so nothing was started. Look at the workload gate in the namespace previews.".to_string());
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    Ok(())
}

/// What a copy needs to know about the cluster. Read again each time: a server can get another address.
pub async fn place(client: &Client, settings: &Settings) -> Result<objects::Place, String> {
    wait_for_gate(client).await?;
    let traefik = traefik(client).await?.ok_or("Traefik is gone from this cluster, so a copy would have no address")?;
    let services: Api<Service> = Api::default_namespaced(client.clone());
    let service = within("read the address of the cluster", GRANT, services.get("kubernetes")).await?;
    let slices = Api::<EndpointSlice>::default_namespaced(client.clone());
    let slices = within("read the address of the cluster", GRANT, slices.list(&ListParams::default().labels("kubernetes.io/service-name=kubernetes"))).await?;
    let own = service.spec.and_then(|s| s.cluster_ip).map(|ip| (ip, 443));
    let behind = slices.items.iter().filter(|s| s.address_type == "IPv4").flat_map(|s| {
        let port = s.ports.iter().flatten().find_map(|p| p.port).unwrap_or(6443);
        s.endpoints.iter().flatten().flat_map(|e| &e.addresses).map(move |address| (address.clone(), port as u16))
    });
    let api = own.into_iter().chain(behind).filter(|(ip, _)| ip.parse::<std::net::Ipv4Addr>().is_ok()).collect();
    let gate = within("read the login page", GRANT, Api::<Service>::namespaced(client.clone(), HOME).get(LOGIN)).await?;
    let gate = gate.spec.and_then(|s| s.cluster_ip).ok_or("The login page has no address in the cluster. Set up again.")?;
    let classes: Vec<PriorityClass> = list_all(client, "list priority classes").await?;
    let usual_priority = classes.into_iter().find(|c| c.global_default == Some(true)).and_then(|c| c.metadata.name);
    let nodes: Vec<Node> = list_all(client, "list the servers").await?;
    let servers = nodes.iter().flat_map(|n| n.status.iter().flat_map(|s| s.addresses.iter().flatten())).map(|a| a.address.clone()).filter(|ip| ip.parse::<std::net::Ipv4Addr>().is_ok()).collect();
    Ok(objects::Place { servers, traefik: traefik.namespace, class: traefik.class, api, usual_priority, own_certificate: settings.certificate == Certificate::Each, gate })
}

pub fn bytes(settings: &Settings) -> i64 {
    settings.memory * GB
}

/// Where a name under `domain` leads now. Empty = nowhere.
pub async fn resolve(domain: &str) -> Result<Vec<String>, String> {
    if !name::is_domain(domain) {
        return Err(format!("'{domain}' is not an address such as preview.example.com"));
    }
    // A name that nobody asked for before, so no server has an old answer.
    let name = format!("check-{}.{domain}:443", &uuid::Uuid::new_v4().simple().to_string()[..8]);
    let found = tokio::time::timeout(Duration::from_secs(8), tokio::net::lookup_host(name)).await;
    let mut all: Vec<String> = found.ok().and_then(Result::ok).into_iter().flatten().map(|a| a.ip().to_string()).collect();
    all.sort();
    all.dedup();
    Ok(all)
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster/previews/setup.rs"]
mod tests;
