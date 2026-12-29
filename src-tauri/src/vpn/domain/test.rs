//! Tests a private domain, and keeps what came out.

use crate::cluster::service::SharedClusterManager;
use crate::db::DbPool;
use crate::project;
use crate::server::model::Server;
use crate::server::service;
use crate::ssh::{shell_quote, SshSession};
use crate::vpn::client::own_address;
use crate::vpn::domain::{cluster, is_public, look, repository, Domain, Tested};
use crate::vpn::model::Gateway;
use crate::vpn::probe::{self, decide, Answer, From, Outside, Verdict, FORBIDDEN, NOTHING_LISTENS};
use crate::vpn::repository as gateways;
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

/// A command on a stuck server can hang for good, and would stop the regular test with it.
const WITHIN: Duration = Duration::from_secs(90);

async fn resolve(name: &str) -> Vec<IpAddr> {
    let mut found: Vec<IpAddr> = tokio::net::lookup_host((name, 443)).await.map(|all| all.map(|address| address.ip()).collect()).unwrap_or_default();
    found.sort();
    found.dedup();
    found
}

/// Public addresses the name leads to that are not this server's, for example Cloudflare.
fn others(own: &[IpAddr], named: &[IpAddr]) -> Vec<IpAddr> {
    named.iter().filter(|address| is_public(address) && !own.contains(address)).copied().collect()
}

/// Puts what this computer and the server itself see side by side. A filter or a sign-in page of
/// the network here can answer in place of the server, in both directions.
fn compare(here: Option<Outside>, itself: Option<Outside>, was_private: bool) -> Outside {
    let (here, itself) = match (here, itself) {
        (Some(here), Some(itself)) => (here, itself),
        // Without the second opinion, a page can still be that of a hotel.
        (Some(here), None) if was_private && !here.alive => {
            return here.map(None, |answer, _| match answer {
                // A filter refuses in place of the server just as well.
                Answer::Answers { .. } | Answer::Refuses { .. } => Answer::NotKnown { why: "Something answers, but neither this computer nor the app reaches the server. Your network may answer in its place.".to_string() },
                other => other,
            });
        }
        (Some(only), None) | (None, Some(only)) => return only,
        (None, None) => unreachable!("at least one of them was asked"),
    };
    // This computer does not reach the address at all, for example without IPv6.
    if !here.alive && here.says_nothing() && here.open_ports.is_empty() {
        return itself;
    }
    here.map(Some(&itself), |here, itself| match (&here, itself) {
        (Answer::Answers { .. }, Some(Answer::Refuses { why })) if why != NOTHING_LISTENS => {
            Answer::NotKnown { why: "This computer gets in, but the server itself is refused. The rule lets your network in too, or your network answers in place of the server.".to_string() }
        }
        (Answer::Refuses { why }, Some(Answer::Answers { .. })) if why != NOTHING_LISTENS => {
            Answer::NotKnown { why: "This computer is refused, but the server itself gets in. The rule lets the server in, or a filter in your network refuses in its place.".to_string() }
        }
        // A block of this computer's address looks the same as a firewall for everybody.
        (Answer::Refuses { .. } | Answer::Silent, Some(Answer::Answers { .. })) => {
            Answer::NotKnown { why: "This computer gets no answer, but the server itself gets a page. So the proxy does not refuse, and others may get in.".to_string() }
        }
        (Answer::NotKnown { .. }, Some(refuses @ Answer::Refuses { .. })) => refuses.clone(),
        _ => here,
    })
}

/// Traefik answers 404 for every name while a container is stopped. That is no page of the domain.
async fn without_empty_proxy(found: Outside) -> Outside {
    let is_404 = |answer: &Answer| *answer == Answer::Answers { status: 404 };
    let nobody = |port, https| probe::ask("nobody-asks-this.invalid", SocketAddr::new(found.address, port), https, "/");
    let any = |https: bool| {
        let front = if https { &found.https } else { &found.http };
        is_404(front) || found.paths.iter().any(|one| is_404(if https { &one.https } else { &one.http }))
    };
    let (https, http) = tokio::join!(async { any(true) && is_404(&nobody(443, true).await) }, async { any(false) && is_404(&nobody(80, false).await) });
    let empty = |answer: Answer, is_empty: bool| if is_empty && is_404(&answer) { Answer::NotKnown { why: "The proxy answers 404 for every name, so the website may not run now.".to_string() } } else { answer };
    let mut found = found;
    found.https = empty(found.https, https);
    found.http = empty(found.http, http);
    for one in &mut found.paths {
        one.https = empty(one.https.clone(), https);
        one.http = empty(one.http.clone(), http);
    }
    found
}

async fn ask_own(session: Option<&SshSession>, server: &Server, gateway: &Gateway, domain: &Domain, address: IpAddr) -> Outside {
    // An address of a cluster is not one of the gateway's server.
    let (alive, from) = if domain.in_cluster.is_some() { (443, From::OtherServer) } else { (server.port as u16, From::ItSelf) };
    let ports: Vec<u16> = domain.ports.iter().chain(domain.unsure.iter().filter(|port| !domain.fine_ports.contains(port))).copied().collect();
    let paths = domain.asked_paths();
    let here = async {
        if probe::is_through_vpn(gateway, address) {
            return None;
        }
        let mut found = without_empty_proxy(probe::outside_from_here(&domain.domain, address, alive, &ports, &paths).await).await;
        // A website without HTTPS, where port 443 cannot show that the address is reached.
        found.alive |= domain.in_cluster.is_some() && matches!(found.http, Answer::Refuses { .. } | Answer::OnlyHttps);
        Some(found)
    };
    let itself = async {
        let session = session?;
        Some(probe::outside_from_server(session, &domain.domain, address, from, alive, &ports, &paths).await)
    };
    let (mut here, itself) = tokio::join!(here, itself);
    if let (Some(here), None, true) = (&mut here, &itself, domain.in_cluster.is_some()) {
        // Only the website itself shows that a cluster is reached, and a filter can stand in for it.
        here.alive = false;
    }
    let mut found = if here.is_none() && itself.is_none() {
        Outside::not_known(address, From::ItSelf, format!("It cannot be asked from this computer, and {} did not answer.", server.name))
    } else {
        compare(here, itself, domain.was_private)
    };
    (found.unsure_ports, found.open_ports) = found.open_ports.into_iter().partition(|port| !domain.ports.contains(port));
    found
}

/// A proxy at another address decides by itself who gets in, for example only browsers. So its
/// refusal proves nothing.
async fn ask_other(domain: &Domain, address: IpAddr, named_there: Option<&[IpAddr]>) -> Outside {
    let found = probe::outside_from_here(&domain.domain, address, 443, &[], &domain.asked_paths()).await;
    found.map(None, |answer, _| match answer {
        // Networks with a filter or a sign-in page also lie about names.
        Answer::Answers { .. } if !named_there.map_or(!domain.was_private, |named| named.contains(&address)) => {
            Answer::NotKnown { why: "Only this computer is led there, not the server. Your network may answer for the domain.".to_string() }
        }
        Answer::Answers { .. } | Answer::OnlyHttps => answer,
        _ => Answer::NotKnown { why: "The domain still leads there, and it is not an address of this server. Change DNS as shown below.".to_string() },
    })
}

async fn resolve_there(session: &SshSession, name: &str) -> Option<Vec<IpAddr>> {
    let output = session.execute_full(&format!("getent ahosts {}; echo end", shell_quote(name))).await.ok()?;
    output.stdout.lines().any(|line| line == "end").then(|| output.stdout.lines().filter_map(|line| line.split_whitespace().next()?.parse().ok()).collect())
}

/// The proxy refused at least once with the answer of the rule. That nothing answers at all is
/// also closed, but then there is no website that DNS could lead to.
fn rule_is_live(own: &[Outside]) -> bool {
    let refuses = |answer: &Answer| matches!(answer, Answer::Refuses { why } if why == FORBIDDEN);
    decide(own.to_vec(), None).closed && own.iter().any(|one| refuses(&one.https) || refuses(&one.http))
}

/// A node that is closed answers on no port at all. That this is no failure on the way shows
/// another address of the same cluster.
fn reached_together(own: &mut [Outside]) {
    for v4 in [true, false] {
        if own.iter().any(|one| one.address.is_ipv4() == v4 && one.alive) {
            own.iter_mut().filter(|one| one.address.is_ipv4() == v4).for_each(|one| one.alive = true);
        }
    }
}

/// The application itself can answer 403, also when the path has no rule.
fn doubt_refused_inside(outside: &mut [Outside], refused_inside: &[String]) -> Option<String> {
    let mut doubted = None;
    let mut doubt = |path: &str, answer: &mut Answer| {
        if matches!(answer, Answer::Refuses { why } if why == FORBIDDEN) {
            *answer = Answer::NotKnown { why: "It answers 403 through the VPN too, so the application may refuse and not the rule. Test a path that opens for you.".to_string() };
            doubted.get_or_insert(format!("{path} answered 403 through the VPN too, so the application may refuse and not the rule."));
        }
    };
    for one in outside.iter_mut().flat_map(|one| &mut one.paths).filter(|one| refused_inside.contains(&one.path)) {
        doubt(&one.path, &mut one.https);
        doubt(&one.path, &mut one.http);
    }
    doubted
}

/// This computer is one of the gateway's devices. The same range can also be a network at home.
async fn is_device(pool: &DbPool, gateway: &Gateway) -> bool {
    let Some(own) = gateway.address().ok().and_then(own_address) else { return false };
    gateways::devices(pool, &gateway.id).await.is_ok_and(|all| all.iter().any(|device| device.address == own.to_string()))
}

async fn ask(pool: &DbPool, session: Option<&SshSession>, server: &Server, gateway: &Gateway, domain: &Domain, problem: Option<String>) -> Result<Tested, String> {
    let target = domain.target(gateway)?;
    let (endpoint, named) = tokio::join!(resolve(&gateway.endpoint), resolve(&domain.domain));
    // The Ingress says where a cluster can be reached. The gateway is only the way in.
    let endpoint: Vec<IpAddr> = endpoint.into_iter().filter(|address| is_public(address) && domain.in_cluster.is_none()).collect();
    let mut own: Vec<IpAddr> = endpoint.iter().copied().chain(domain.addresses.iter().filter_map(|address| address.parse().ok()).filter(is_public)).collect();
    own.sort();
    own.dedup();
    let foreign = others(&own, &named);
    let outside = async {
        let named_there = match session {
            Some(session) if !foreign.is_empty() => resolve_there(session, &domain.domain).await,
            _ => None,
        };
        let (mut own, foreign) = tokio::join!(
            futures::future::join_all(own.iter().map(|address| ask_own(session, server, gateway, domain, *address))),
            futures::future::join_all(foreign.iter().map(|address| ask_other(domain, *address, named_there.as_deref()))),
        );
        if domain.in_cluster.is_some() {
            reached_together(&mut own);
        }
        let rule_is_live = rule_is_live(&own);
        own.extend(foreign);
        (own, rule_is_live)
    };
    let paths = domain.asked_paths();
    let refused_inside = || async {
        let asked = futures::future::join_all(paths.iter().map(|path| async move {
            let (https, http) = tokio::join!(
                probe::ask(&domain.domain, SocketAddr::new(target.into(), 443), true, path),
                probe::ask(&domain.domain, SocketAddr::new(target.into(), 80), false, path),
            );
            [https, http].iter().any(|answer| matches!(answer, Answer::Refuses { why } if why == FORBIDDEN)).then(|| path.clone())
        }));
        asked.await.into_iter().flatten().collect::<Vec<String>>()
    };
    let inside = async {
        if !probe::is_through_vpn(gateway, target.into()) || !is_device(pool, gateway).await {
            return None;
        }
        let answer = probe::ask(&domain.domain, SocketAddr::new(target.into(), 443), true, "/").await;
        if matches!(answer, Answer::Answers { .. }) {
            return Some((answer, refused_inside().await));
        }
        // A website without HTTPS.
        let plain = probe::ask(&domain.domain, SocketAddr::new(target.into(), 80), false, "/").await;
        Some((if matches!(plain, Answer::Answers { .. }) { plain } else { answer }, refused_inside().await))
    };
    let ((mut outside, rule_is_live), inside) = tokio::join!(outside, inside);
    let mut doubt = None;
    let inside = inside.map(|(answer, refused)| {
        doubt = doubt_refused_inside(&mut outside, &refused);
        if !matches!(answer, Answer::Answers { .. }) {
            doubt = Some("The last test through the VPN got no page either.".to_string());
        }
        answer
    });
    let mut finding = decide(outside, inside);
    // What was not asked must not count as closed.
    let missing = if problem.is_some() {
        problem
    } else if domain.in_cluster.is_some() {
        own.is_empty().then(|| "The Ingress names no public address, so nobody could ask from outside.".to_string())
    } else if endpoint.is_empty() {
        Some(format!("No public address was found for {}, so nobody could ask from outside.", gateway.endpoint))
    } else {
        (!domain.looked).then(|| format!("{} could not be looked at yet, so its open ports are not known.", server.name))
    };
    let rule_is_live = rule_is_live && missing.is_none();
    if let (Some(why), true) = (missing, finding.verdict != Verdict::Public) {
        (finding.verdict, finding.why, finding.closed) = (Verdict::Unknown, why, false);
    }
    Ok(Tested { finding, rule_is_live, doubt, leads_to_vpn: named == [IpAddr::V4(target)], leads_to: named.iter().map(IpAddr::to_string).collect() })
}

/// Private domains that this computer cannot open now, because it is not on their VPN. That they do
/// not answer says nothing about the website.
pub async fn out_of_reach(pool: &DbPool) -> HashSet<String> {
    let mut found = HashSet::new();
    for domain in repository::list(pool).await.unwrap_or_default() {
        // `told`: it was public at last, so an outage concerns everybody.
        if !domain.was_private || domain.told || domain.state == Some(Verdict::Public) {
            continue;
        }
        let Ok(gateway) = gateways::find(pool, &domain.gateway_id).await else { continue };
        let connected = domain.target(&gateway).is_ok_and(|target| probe::is_through_vpn(&gateway, target.into())) && is_device(pool, &gateway).await;
        if !connected {
            found.insert(domain.domain);
        }
    }
    found
}

/// Once the inside was proven, a refusal outside is enough: the watch also runs while this
/// computer is not on the VPN.
fn state_of(found: &probe::Finding, was_private: bool, doubt: Option<&str>) -> (Verdict, String) {
    if found.verdict == Verdict::Unknown && found.closed && found.inside.is_none() && was_private {
        if let Some(doubt) = doubt {
            return (Verdict::Unknown, format!("{doubt} Connect this computer to the VPN and test again."));
        }
        return (Verdict::VpnOnly, "Refused outside. The inside was tested before; this computer is not on the VPN now.".to_string());
    }
    (found.verdict, found.why.clone())
}

/// The folder of the project's Compose file: Compose marks its containers with it.
pub async fn folder_of(pool: &DbPool, project_id: Option<&str>) -> Result<Option<String>, String> {
    let Some(id) = project_id else { return Ok(None) };
    let project = project::repository::find(pool, id).await?;
    Ok(Some(compose_folder(&project.deploy_path, &project.compose_file)))
}

fn compose_folder(deploy_path: &str, compose_file: &str) -> String {
    match compose_file.rsplit_once('/') {
        Some(("", _)) => "/".to_string(),
        Some((folder, _)) if folder.starts_with('/') => folder.to_string(),
        Some((folder, _)) => format!("{}/{folder}", deploy_path.trim_end_matches('/')),
        None => deploy_path.to_string(),
    }
}

async fn look_and_ask(pool: &DbPool, clusters: &SharedClusterManager, server: &Server, gateway: &Gateway, id: &str) -> Result<Tested, String> {
    let domain = repository::find(pool, id).await?;
    let session = service::ssh_session_long_lived(server).await.ok();
    let mut problem = None;
    // Without an answer the earlier list is tested.
    match (&session, &domain.in_cluster) {
        (Some(session), Some(place)) => {
            let found = async {
                let conn = clusters.get(pool, &place.cluster_id).await?;
                cluster::look(&conn.client, session, gateway, &place.namespace, &place.ingress, &domain.domain).await
            };
            problem = match found.await {
                Ok(found) => {
                    repository::set_found(pool, id, &[], &found.unsure, &found.addresses, &found.paths).await?;
                    let same_way = found.ways.contains(&place.way);
                    found.gaps.into_iter().next().or_else(|| (!same_way).then(|| format!("The way from the gateway to the cluster at {} is no longer the same. Take the domain off the list and add it again.", place.way.target)))
                }
                // The Ingress can be gone, or lead elsewhere.
                Err(why) => Some(format!("The cluster could not be looked at: {why}")),
            };
        }
        (Some(session), None) => {
            let folder = folder_of(pool, domain.project_id.as_deref()).await?;
            if let Ok(found) = look::look(session, &domain.domain, folder.as_deref(), server.port as u16).await {
                repository::set_found(pool, id, &found.ports, &found.unsure, &found.addresses, &[]).await?;
            }
        }
        (None, _) => {}
    }
    ask(pool, session.as_ref(), server, gateway, &repository::find(pool, id).await?, problem).await
}

/// One test at a time for each domain: an older one must not write over a newer one.
pub fn lock(id: &str) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: LazyLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = LazyLock::new(Default::default);
    LOCKS.lock().unwrap_or_else(|e| e.into_inner()).entry(id.to_string()).or_default().clone()
}

/// A test that fails also ends in a state: the one before would be a promise.
pub async fn run(pool: &DbPool, clusters: &SharedClusterManager, server: &Server, gateway: &Gateway, id: &str) -> Result<Domain, String> {
    let lock = lock(id);
    let _one = lock.lock().await;
    let before = repository::find(pool, id).await?;
    let tested = tokio::time::timeout(WITHIN, look_and_ask(pool, clusters, server, gateway, id)).await.unwrap_or_else(|_| Err(format!("The test took too long. {} may be stuck.", server.name)));
    let now = chrono::Utc::now().to_rfc3339();
    match &tested {
        Ok(tested) => {
            let (state, why) = state_of(&tested.finding, before.was_private, before.doubt.as_deref());
            if tested.finding.inside.is_some() {
                repository::set_doubt(pool, id, tested.doubt.as_deref()).await?;
            }
            repository::set_tested(pool, id, state, &why, Some(tested), &now).await?;
        }
        Err(why) => repository::set_tested(pool, id, Verdict::Unknown, why, None, &now).await?,
    }
    repository::find(pool, id).await
}

#[cfg(test)]
#[path = "../../../tests/unit/vpn/domain/test.rs"]
mod tests;
