//! What leads to a domain that a Kubernetes cluster serves. Changes nothing.

use crate::net::Net;
use crate::server::security::{Finding, Level};
use crate::ssh::SshSession;
use crate::vpn::domain::is_public;
use crate::vpn::domain::lines::{Lines, Proxy};
use crate::vpn::model::Gateway;
use k8s_openapi::api::core::v1::{Node, Service};
use k8s_openapi::api::networking::v1::Ingress;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use kube::api::{ApiResource, DynamicObject, GroupVersionKind, ListParams};
use kube::{Api, Client};
use serde::Serialize;
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};

pub const MIDDLEWARES: &str = "traefik.ingress.kubernetes.io/router.middlewares";
pub const ALLOWED: &str = "nginx.ingress.kubernetes.io/whitelist-source-range";

const MOST_PATHS: usize = 40;

/// One way from the VPN to the cluster.
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
pub struct Way {
    /// Where the name has to lead.
    pub target: Ipv4Addr,
    /// Whom the cluster has to let in: the gateway, behind which the devices are hidden.
    pub allow: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ClusterLook {
    pub findings: Vec<Finding>,
    pub ready: bool,
    pub proxy: Option<Proxy>,
    pub ways: Vec<Way>,
    /// Public addresses at which the cluster serves the domain.
    pub addresses: Vec<String>,
    /// Of every Ingress with this domain. Each can lead past the rule of another one.
    pub paths: Vec<String>,
    /// Node ports, and other ports of a load balancer: open past the Ingress.
    pub unsure: Vec<u16>,
    /// What leads to the domain and cannot be tested. With one of these it is never "VPN only".
    pub gaps: Vec<String>,
}

fn finding(level: Level, title: &str, detail: impl Into<String>, items: Vec<String>) -> Finding {
    Finding { level, title: title.to_string(), detail: detail.into(), items }
}

fn full_name(meta: &ObjectMeta) -> String {
    format!("{}/{}", meta.namespace.as_deref().unwrap_or_default(), meta.name.as_deref().unwrap_or_default())
}

/// A tool that writes the Ingress again from its own files.
pub fn owner(meta: &ObjectMeta) -> Option<&'static str> {
    let label = |key: &str| meta.labels.as_ref().and_then(|all| all.get(key));
    let annotation = |key: &str| meta.annotations.as_ref().and_then(|all| all.get(key));
    let manager = |name: &str| meta.managed_fields.iter().flatten().any(|field| field.manager.as_deref().is_some_and(|manager| manager.contains(name)));
    if annotation("argocd.argoproj.io/tracking-id").is_some() || label("argocd.argoproj.io/instance").is_some() || manager("argocd") {
        return Some("Argo CD");
    }
    if label("kustomize.toolkit.fluxcd.io/name").is_some() || label("helm.toolkit.fluxcd.io/name").is_some() {
        return Some("Flux");
    }
    (annotation("meta.helm.sh/release-name").is_some() || label("app.kubernetes.io/managed-by").is_some_and(|by| by == "Helm")).then_some("Helm")
}

pub fn class(ingress: &Ingress) -> String {
    let named = ingress.spec.as_ref().and_then(|spec| spec.ingress_class_name.clone());
    named.or_else(|| ingress.metadata.annotations.as_ref()?.get("kubernetes.io/ingress.class").cloned()).unwrap_or_default()
}

pub fn which(class: &str) -> Option<Proxy> {
    let class = class.to_lowercase();
    if class.contains("traefik") { Some(Proxy::Traefik) } else if class.contains("nginx") { Some(Proxy::Nginx) } else { None }
}

/// `None`, `*` and `*.example.com` serve the domain too.
fn serves(host: Option<&str>, domain: &str) -> bool {
    match host.unwrap_or("*") {
        "*" | "" => true,
        host => host.eq_ignore_ascii_case(domain) || host.strip_prefix("*.").is_some_and(|rest| domain.split_once('.').is_some_and(|(_, parent)| parent.eq_ignore_ascii_case(rest))),
    }
}

fn paths(ingress: &Ingress, domain: &str) -> Vec<String> {
    let rules = ingress.spec.iter().flat_map(|spec| spec.rules.iter().flatten());
    let paths = rules.filter(|rule| serves(rule.host.as_deref(), domain)).flat_map(|rule| rule.http.iter().flat_map(|http| &http.paths));
    paths.filter_map(|path| path.path.clone()).collect()
}

/// Paths to ask in place of a pattern of nginx, such as `/api(/|$)(.*)`. `None` when nobody can
/// say which path it matches.
fn askable(path: &str) -> Option<Vec<String>> {
    const ANY_REST: [&str; 8] = ["(/|$)(.*)", "/?(.*)", "/(.*)", "/.*", "(.*)", ".*", "/?$", "$"];
    let mut start = path.trim_start_matches('^');
    let whole = start.len();
    while let Some(shorter) = ANY_REST.iter().find_map(|rest| start.strip_suffix(rest)) {
        start = shorter;
    }
    if start.contains(['(', '*', '[', '^', '$', '\\', '|', '?', '+', '{']) || !(start.is_empty() || start.starts_with('/')) {
        return None;
    }
    let start = start.trim_end_matches('/');
    Some(if start.is_empty() { vec!["/".to_string()] } else if whole == path.len() && path.trim_end_matches('/') == start { vec![path.to_string()] } else { vec![start.to_string(), format!("{start}/")] })
}

/// It lets in only the gateway, so a path of it that cannot be asked is closed too.
fn has_rule(ingress: &Ingress, ways: &[Way]) -> bool {
    let allowed = ingress.metadata.annotations.as_ref().and_then(|all| all.get(ALLOWED));
    allowed.is_some_and(|allowed| ways.iter().any(|way| way.allow == allowed.trim()))
}

/// Services that the Ingresses of the domain lead to, and others in front of the same pods.
fn same_pods<'a>(facts: &'a Facts, domain: &str) -> Vec<&'a Service> {
    let mut names = Vec::new();
    for ingress in facts.ingresses.iter().filter(|ingress| leads_to(ingress, domain)) {
        let Some(spec) = &ingress.spec else { continue };
        let of_rules = spec.rules.iter().flatten().filter(|rule| serves(rule.host.as_deref(), domain)).flat_map(|rule| rule.http.iter().flat_map(|http| &http.paths)).map(|path| &path.backend);
        names.extend(of_rules.chain(&spec.default_backend).filter_map(|backend| Some((ingress.metadata.namespace.clone(), backend.service.as_ref()?.name.clone()))));
    }
    let selector = |service: &Service| service.spec.as_ref().and_then(|spec| spec.selector.clone()).filter(|labels| !labels.is_empty());
    let behind: Vec<_> = facts.services.iter().filter(|service| names.iter().any(|(namespace, name)| *namespace == service.metadata.namespace && Some(name) == service.metadata.name.as_ref())).collect();
    facts
        .services
        .iter()
        .filter(|service| {
            behind.iter().any(|other| {
                other.metadata.namespace == service.metadata.namespace && (other.metadata.name == service.metadata.name || selector(service).is_some_and(|labels| selector(other).is_some_and(|others| may_be_same(&labels, &others))))
            })
        })
        .collect()
}

/// One pod can have both sets of labels, and something speaks for it.
fn may_be_same(one: &BTreeMap<String, String>, other: &BTreeMap<String, String>) -> bool {
    let mut shared = one.iter().filter_map(|(key, value)| Some(value == other.get(key)?)).peekable();
    shared.peek().is_some() && shared.all(|same| same)
}

fn service_addresses(service: &Service) -> (Vec<IpAddr>, Vec<String>) {
    let all = service.status.iter().flat_map(|status| status.load_balancer.iter()).flat_map(|balancer| balancer.ingress.iter().flatten());
    let (mut addresses, mut names) = (Vec::new(), Vec::new());
    for one in all {
        addresses.extend(one.ip.as_ref().and_then(|ip| ip.parse::<IpAddr>().ok()));
        names.extend(one.hostname.clone());
    }
    addresses.extend(service.spec.iter().flat_map(|spec| spec.external_ips.iter().flatten()).filter_map(|ip| ip.parse::<IpAddr>().ok()));
    (addresses, names)
}

/// Load balancer names behind which the domain can be reached.
fn names_to_resolve(facts: &Facts, domain: &str) -> Vec<String> {
    let of_ingresses = facts.ingresses.iter().filter(|ingress| leads_to(ingress, domain)).flat_map(|ingress| status_addresses(ingress).1);
    let mut names: Vec<String> = of_ingresses.chain(same_pods(facts, domain).into_iter().flat_map(|service| service_addresses(service).1)).collect();
    names.sort();
    names.dedup();
    names
}

fn leads_to(ingress: &Ingress, domain: &str) -> bool {
    ingress.spec.iter().any(|spec| spec.rules.iter().flatten().any(|rule| serves(rule.host.as_deref(), domain)) || spec.default_backend.is_some())
}

fn status_addresses(ingress: &Ingress) -> (Vec<IpAddr>, Vec<String>) {
    let all = ingress.status.iter().flat_map(|status| status.load_balancer.iter()).flat_map(|balancer| balancer.ingress.iter().flatten());
    let (mut addresses, mut names) = (Vec::new(), Vec::new());
    for one in all {
        addresses.extend(one.ip.as_ref().and_then(|ip| ip.parse::<IpAddr>().ok()));
        names.extend(one.hostname.clone());
    }
    (addresses, names)
}

fn internal_addresses(nodes: &[Node]) -> impl Iterator<Item = IpAddr> + '_ {
    node_addresses(nodes, &["InternalIP"])
}

fn node_addresses<'a>(nodes: &'a [Node], kinds: &'a [&str]) -> impl Iterator<Item = IpAddr> + 'a {
    nodes.iter().flat_map(|node| node.status.iter()).flat_map(|status| status.addresses.iter().flatten()).filter(|address| kinds.contains(&address.type_.as_str())).filter_map(|address| address.address.parse().ok())
}

/// What the cluster says, before anybody asks the gateway.
struct Facts {
    ingresses: Vec<Ingress>,
    services: Vec<Service>,
    nodes: Vec<Node>,
    /// Addresses behind the names in the status, as with a load balancer of Amazon.
    named: Vec<IpAddr>,
    /// Other kinds of routes for the domain, which the app does not understand.
    routes: Vec<String>,
}

/// Private addresses of the cluster that the VPN has a route to.
fn targets(facts: &Facts, chosen: &Ingress, gateway: &Gateway) -> Result<Vec<Ipv4Addr>, String> {
    let routes = gateway.route_nets()?;
    let all = status_addresses(chosen).0.into_iter().chain(internal_addresses(&facts.nodes));
    let mut found = Vec::new();
    for address in all {
        if let IpAddr::V4(address) = address {
            if !found.contains(&address) && routes.iter().any(|route| route.contains(&Net { address, bits: 32 })) {
                found.push(address);
            }
        }
    }
    Ok(found)
}

fn judge(facts: &Facts, chosen: &Ingress, domain: &str, ways: Vec<Way>, routes: &[String]) -> ClusterLook {
    let (mut findings, mut gaps) = (Vec::new(), facts.routes.clone());
    let class = class(chosen);
    let proxy = which(&class);
    findings.push(match proxy {
        Some(Proxy::Nginx) => finding(Level::Warning, "Ingress controller", format!("{class}. The community project ingress-nginx is no longer developed, so it gets no security fixes. Plan to replace it."), vec![]),
        Some(_) => finding(Level::Fine, "Ingress controller", class, vec![]),
        None => finding(Level::Warning, "Ingress controller", format!("{}. Any rule works that refuses everybody but the gateway: the test decides.", if class.is_empty() { "Its kind is not written in the Ingress".to_string() } else { class }), vec![]),
    });
    if let Some(owner) = owner(&chosen.metadata) {
        findings.push(finding(Level::Fine, "Who writes this Ingress", format!("{owner}. Change its source: what you change in the cluster only, it would write over."), vec![]));
    }
    findings.push(if ways.is_empty() {
        let networks = if routes.is_empty() { "it has no private network".to_string() } else { format!("its networks are {}", routes.join(", ")) };
        finding(Level::Bad, "No way from the VPN to the cluster", format!("The gateway must reach a private address of the cluster on port 443 or 80, and {networks}. Install a gateway inside the private network of the cluster, with that network in its settings."), vec![])
    } else {
        finding(Level::Fine, "The gateway reaches the cluster", "It answers at a private address", ways.iter().map(|way| way.target.to_string()).collect())
    });
    // The gateway hides the devices behind its own address, which everybody could then have.
    let on_node: Vec<String> = ways.iter().filter(|way| internal_addresses(&facts.nodes).any(|node| way.allow == format!("{node}/32"))).map(|way| way.allow.clone()).collect();
    if !on_node.is_empty() {
        gaps.push("The gateway runs on a node of the cluster, so the rule would also let in visitors who arrive with the address of that node.".to_string());
        findings.push(finding(Level::Bad, "The gateway is a node of the cluster", "Visitors can arrive with the address of a node, and the rule would let them in. Install a gateway on a server that is in the private network, but not in the cluster.", on_node));
    }
    // Only `Local` keeps the address of the visitor on every kind of cluster.
    let fronts: Vec<&Service> = facts.services.iter().filter(|service| is_front(service)).collect();
    let hiding: Vec<String> = fronts.iter().filter(|service| service.spec.as_ref().is_some_and(|spec| spec.external_traffic_policy.as_deref() != Some("Local"))).map(|service| full_name(&service.metadata)).collect();
    if !hiding.is_empty() {
        findings.push(finding(Level::Warning, "The cluster may hide who a visitor is", "With externalTrafficPolicy: Cluster, visitors can arrive with the address of a node. Then the rule refuses your devices too. Never allow the address of a node: that would let everybody in. Set externalTrafficPolicy: Local first, then look again: with it, only nodes that run the controller answer.", hiding));
    }
    let others: Vec<String> = facts.ingresses.iter().filter(|other| other.metadata.uid != chosen.metadata.uid || full_name(&other.metadata) != full_name(&chosen.metadata)).filter(|other| leads_to(other, domain)).map(|other| full_name(&other.metadata)).collect();
    if !others.is_empty() {
        findings.push(finding(Level::Warning, "Other Ingresses for this domain", "The rule of one does not cover the others. Add it to each of them.", others));
    }
    let mut hosts: Vec<String> = chosen.spec.iter().flat_map(|spec| spec.rules.iter().flatten()).map(|rule| rule.host.clone().unwrap_or_else(|| "every name".to_string())).filter(|host| !host.eq_ignore_ascii_case(domain)).collect();
    hosts.dedup();
    if !hosts.is_empty() {
        findings.push(finding(Level::Warning, "This Ingress has more domains", "The rule closes all of them. If one must stay public, move it to an Ingress of its own first.", hosts));
    }
    findings.push(finding(Level::Warning, "The certificate", "If it renews over a public website (HTTP-01), it will stop renewing. Let cert-manager use a DNS record instead (DNS-01).", vec![]));
    findings.push(finding(Level::Warning, "Who else calls this domain?", "Payment webhooks, CI jobs and uptime monitors from outside will be refused too.", vec![]));

    let serving: Vec<&Ingress> = facts.ingresses.iter().filter(|ingress| leads_to(ingress, domain)).collect();
    let fronts: Vec<_> = serving.iter().map(|ingress| status_addresses(ingress)).collect();
    // A load balancer of the application itself is not the one of the Ingress.
    let is_way_in = |service: &Service| {
        let (addresses, names) = service_addresses(service);
        is_front(service) && fronts.iter().any(|front| front.0.iter().any(|one| addresses.contains(one)) || front.1.iter().any(|one| names.contains(one)))
    };
    let same_pods: Vec<&Service> = same_pods(facts, domain).into_iter().filter(|service| !is_way_in(service)).collect();
    let tcp = |service: &&Service| service.spec.iter().flat_map(|spec| spec.ports.iter().flatten()).filter(|port| port.protocol.as_deref() != Some("UDP")).cloned().collect::<Vec<_>>();
    let mut unsure: Vec<u16> = facts.services.iter().filter(|service| !is_way_in(service)).flat_map(|service| tcp(&service)).filter_map(|port| u16::try_from(port.node_port?).ok()).collect();
    let outside: Vec<&&Service> = same_pods.iter().filter(|service| service_addresses(service) != (vec![], vec![])).collect();
    unsure.extend(outside.iter().flat_map(|service| tcp(service)).filter_map(|port| u16::try_from(port.port).ok()).filter(|port| !matches!(port, 80 | 443)));
    if !outside.is_empty() {
        findings.push(finding(Level::Warning, "The application has an address of its own", "This service leads to it past the Ingress and its rule. Make it a ClusterIP.", outside.iter().map(|service| full_name(&service.metadata)).collect()));
    }
    unsure.sort_unstable();
    unsure.dedup();
    let (mut all_paths, mut patterns) = (Vec::new(), Vec::new());
    for ingress in &serving {
        for path in paths(ingress, domain) {
            match askable(&path) {
                Some(asked) => all_paths.extend(asked.into_iter().filter(|path| path != "/")),
                None if has_rule(ingress, &ways) => {}
                None => patterns.push(format!("{} of {}", path, full_name(&ingress.metadata))),
            }
        }
    }
    all_paths.sort();
    all_paths.dedup();
    if all_paths.len() > MOST_PATHS {
        gaps.push(format!("The Ingresses of this domain have {} paths. The app tests at most {MOST_PATHS}.", all_paths.len()));
        all_paths.truncate(MOST_PATHS);
    }
    if !patterns.is_empty() {
        gaps.push(format!("These paths are patterns, so the app cannot ask them: {}. It counts them as closed once their Ingress has the rule of nginx.", patterns.join(", ")));
    }
    if !gaps.is_empty() {
        findings.push(finding(Level::Warning, "This cannot be tested", "As long as it is so, the domain is never shown as “VPN only”.", gaps.clone()));
    }
    // A node can have its public address in either place.
    let nodes = node_addresses(&facts.nodes, &["InternalIP", "ExternalIP"]);
    let mut addresses: Vec<IpAddr> = fronts.iter().flat_map(|front| front.0.clone()).chain(same_pods.iter().flat_map(|service| service_addresses(service).0)).chain(facts.named.iter().copied()).chain(nodes).filter(is_public).collect();
    addresses.sort();
    addresses.dedup();
    ClusterLook { ready: findings.iter().all(|f| f.level != Level::Bad), findings, proxy, ways, addresses: addresses.iter().map(IpAddr::to_string).collect(), paths: all_paths, unsure, gaps }
}

/// The service of an ingress controller: a load balancer with the ports of a website.
fn is_front(service: &Service) -> bool {
    service.spec.as_ref().is_some_and(|spec| spec.type_.as_deref() == Some("LoadBalancer") && spec.ports.iter().flatten().any(|port| matches!(port.port, 80 | 443)))
}

/// The gateway says which address it uses, and whether the cluster answers there.
fn script(targets: &[Ipv4Addr]) -> String {
    let asks: String = targets
        .iter()
        .map(|target| format!("(for p in 443 80; do if timeout 5 bash -c 'exec 3<>/dev/tcp/{target}/'$p 2>/dev/null; then ip -4 route get {target} | sed -n 's/.* src \\([0-9.]*\\).*/way={target} \\1/p'; break; fi; done) &\n"))
        .collect();
    format!("{asks}wait; echo end")
}

fn read_ways(text: &str, targets: &[Ipv4Addr]) -> Result<Vec<Way>, String> {
    if !text.lines().any(|line| line == "end") {
        return Err("The gateway did not answer completely. Try again.".to_string());
    }
    let mut ways: Vec<Way> = text
        .lines()
        .filter_map(|line| {
            let (target, own) = line.strip_prefix("way=")?.split_once(' ')?;
            let own: Ipv4Addr = own.trim().parse().ok()?;
            Some(Way { target: target.parse().ok()?, allow: format!("{own}/32") })
        })
        .collect();
    // In the order of the cluster, whoever answered first.
    ways.sort_by_key(|way| targets.iter().position(|target| *target == way.target));
    ways.dedup();
    Ok(ways)
}

async fn gather(client: &Client) -> Result<Facts, String> {
    let all = ListParams::default();
    let (ingresses, services, nodes) = (Api::<Ingress>::all(client.clone()), Api::<Service>::all(client.clone()), Api::<Node>::all(client.clone()));
    let (ingresses, services, nodes) = tokio::try_join!(ingresses.list(&all), services.list(&all), nodes.list(&all)).map_err(|e| e.to_string())?;
    Ok(Facts { ingresses: ingresses.items, services: services.items, nodes: nodes.items, named: Vec::new(), routes: Vec::new() })
}

/// Whether a route of Traefik or of the Gateway API can serve the domain.
fn route_serves(route: &DynamicObject, domain: &str) -> bool {
    let spec = &route.data["spec"];
    if let Some(rules) = spec["routes"].as_array() {
        // The dashboard of Traefik, at a port of its own.
        if spec["entryPoints"].as_array().is_some_and(|all| !all.is_empty() && all.iter().all(|one| one == "traefik")) {
            return false;
        }
        return rules.iter().any(|rule| {
            let rule = rule["match"].as_str().unwrap_or_default().to_lowercase();
            !rule.contains("host(") || rule.contains("hostregexp(") || rule.contains(&format!("`{domain}`")) || rule.contains(&format!("\"{domain}\""))
        });
    }
    let names: Vec<&str> = spec["hostnames"].as_array().into_iter().flatten().filter_map(|name| name.as_str()).collect();
    names.is_empty() || names.iter().any(|name| serves(Some(name), domain))
}

/// Routes that are no Ingress. A cluster that does not know their kind has none.
async fn other_routes(client: &Client, domain: &str) -> Result<Vec<String>, String> {
    let groups = client.list_api_groups().await.map_err(|e| e.to_string())?.groups;
    let mut found = Vec::new();
    for (group, kind) in [("traefik.io", "IngressRoute"), ("traefik.containo.us", "IngressRoute"), ("gateway.networking.k8s.io", "HTTPRoute")] {
        let Some(version) = groups.iter().find(|one| one.name == group).and_then(|one| one.preferred_version.as_ref().or(one.versions.first())) else { continue };
        let resource = ApiResource::from_gvk(&GroupVersionKind::gvk(group, &version.version, kind));
        match Api::<DynamicObject>::all_with(client.clone(), &resource).list(&ListParams::default()).await {
            Ok(all) => found.extend(all.items.iter().filter(|route| route_serves(route, domain)).map(|route| format!("The {kind} {} can lead to this domain too. The app does not test it.", full_name(&route.metadata)))),
            // The group is there without this kind.
            Err(kube::Error::Api(status)) if status.code == 404 => {}
            Err(kube::Error::Api(status)) if status.code == 403 => found.push(format!("The app may not read the {kind}s of the cluster, which can lead to this domain too. deploy/panel-rbac.yaml has the right for it.")),
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(found)
}

pub async fn look(client: &Client, session: &SshSession, gateway: &Gateway, namespace: &str, name: &str, domain: &str) -> Result<ClusterLook, String> {
    let mut facts = gather(client).await?;
    let wanted = format!("{namespace}/{name}");
    let chosen = facts.ingresses.iter().find(|one| full_name(&one.metadata) == wanted).cloned().ok_or_else(|| format!("The Ingress {wanted} is no longer in the cluster"))?;
    if !leads_to(&chosen, domain) {
        return Err(format!("The Ingress {wanted} does not serve {domain}"));
    }
    facts.routes = other_routes(client, domain).await?;
    for host in names_to_resolve(&facts, domain) {
        let found = tokio::net::lookup_host((host.as_str(), 443)).await.map_err(|_| format!("The address of the load balancer {host} was not found"))?;
        facts.named.extend(found.map(|address| address.ip()));
    }
    let targets = targets(&facts, &chosen, gateway)?;
    let ways = if targets.is_empty() {
        Vec::new()
    } else {
        read_ways(&session.execute_full(&script(&targets)).await.map_err(|e| e.to_string())?.stdout, &targets)?
    };
    Ok(judge(&facts, &chosen, domain, ways, &gateway.routes))
}

impl Way {
    /// It comes back from the window, and ends up in lines that a person copies.
    pub fn check(&self, gateway: &Gateway) -> Result<(), String> {
        let routed = gateway.route_nets()?.iter().any(|route| route.contains(&Net { address: self.target, bits: 32 }));
        let one_address = Net::parse(&self.allow).is_some_and(|net| net.bits == 32);
        if routed && one_address { Ok(()) } else { Err("The gateway has no way to this address of the cluster. Look again.".to_string()) }
    }
}

/// What to put into the source of the Ingress.
pub fn lines(namespace: &str, allow: &str) -> Vec<Lines> {
    vec![
        Lines {
            proxy: Proxy::Traefik,
            place: "One new object, and an annotation on the Ingress",
            text: format!(
                "apiVersion: traefik.io/v1alpha1\nkind: Middleware\nmetadata:\n  name: vpn-only\n  namespace: {namespace}\nspec:\n  ipAllowList:\n    sourceRange:\n      - {allow}   # the VPN gateway\n---\n# On the Ingress:\nmetadata:\n  annotations:\n    {MIDDLEWARES}: {namespace}-vpn-only@kubernetescrd\n"
            ),
            note: "If the annotation has middlewares already, put this one first, with a comma behind it. Traefik 2 calls it ipWhiteList. If Traefik cannot find the object, it answers 404 to everybody.",
        },
        Lines {
            proxy: Proxy::Nginx,
            place: "An annotation on the Ingress",
            text: format!("metadata:\n  annotations:\n    {ALLOWED}: {allow}   # the VPN gateway\n"),
            note: "If the annotation is there already, replace its value: every address in it gets in without the VPN.",
        },
    ]
}

#[cfg(test)]
#[path = "../../../tests/unit/vpn/domain/cluster.rs"]
mod tests;
