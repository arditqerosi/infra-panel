//! Makes a copy, and brings the newest version of its branch into it.

use super::branches::{self, Branch};
use super::copies::{self, Preview};
use super::objects::{self, NewCopy};
use super::setup::{self, apply, Settings};
use super::{files, name, BRANCH, BY, DONE, GRANT, HOST, NAME, OF, PREVIEW, PROBLEM, STEPS, TOKEN, UNTIL, VERSION};
use crate::cluster::model::Cluster;
use crate::cluster::service::ClusterConn;
use crate::cluster::sharing::limits::{self, POD_SECURITY};
use crate::db::DbPool;
use crate::k8s::rights::{explain, list as list_all, within, ANSWER_WITHIN};
use crate::pipeline::executor::Executor;
use crate::pipeline::registry::{self, ImageCheck};
use crate::pipeline::registry_credentials;
use crate::profile::{self, model::Previews};
use crate::ssh::shell_quote;
use chrono::{DateTime, Duration as Days, Utc};
use k8s_openapi::api::core::v1::{Namespace, Pod, Secret};
use k8s_openapi::api::networking::v1::Ingress;
use kube::api::{DeleteParams, ObjectMeta, Patch, PatchParams, PostParams};
use kube::{Api, Client};
use serde::Serialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;
use uuid::Uuid;

/// The image of the steps can be new to the server.
const START_WITHIN: Duration = Duration::from_secs(240);
const GONE_WITHIN: Duration = Duration::from_secs(60);
const SEND_WITHIN: Duration = Duration::from_secs(280);
const MOST_DAYS: i64 = 30;

/// Everything a person should know before a copy is made.
#[derive(Debug, Serialize)]
pub struct Plan {
    pub name: String,
    pub namespace: String,
    pub host: String,
    pub branch: Branch,
    pub days: i64,
    pub services: Vec<String>,
    /// Bytes.
    pub memory: i64,
    pub pods: i64,
    /// Bytes that all other copies may use, and that all together may.
    pub memory_others: i64,
    pub memory_most: i64,
    pub copies: usize,
    pub copies_most: i64,
    /// Bytes that no program has reserved. `None` = not known.
    pub free: Option<i64>,
    pub images: Vec<ImageCheck>,
    /// What a copy would be refused. `None` = the project's file does not say which files to look at.
    pub files: Option<Vec<String>>,
    /// The branch can read the registry token.
    pub shows_registry_token: bool,
    /// With one of these it cannot be made.
    pub problems: Vec<String>,
    pub warnings: Vec<String>,
}

pub struct Prepared {
    pub plan: Plan,
    spec: Previews,
    settings: Settings,
    registries: BTreeSet<String>,
}

pub fn repo(cluster: &Cluster) -> Result<&str, String> {
    cluster.repo_path.as_deref().filter(|path| !path.is_empty()).ok_or_else(|| "Give the repository path in Settings first".to_string())
}

/// `ghcr.io/acme/shop:sha-{version}` → image and tag.
pub fn image_and_tag(image: &str, version: &str) -> (String, String) {
    let full = image.replace("{version}", version);
    let after_path = full.rfind('/').map_or(0, |at| at + 1);
    match full[after_path..].rfind(':') {
        Some(colon) => (full[..after_path + colon].to_string(), full[after_path + colon + 1..].to_string()),
        None => (full, "latest".to_string()),
    }
}

/// The registry of an image, such as `ghcr.io`.
fn registry_of(image: &str) -> String {
    registry::parse_image(image).host
}

/// Where the saved token may be used. A branch could name a server of its own in its file and get
/// the token sent there, so only registries count that the project's checked out file names.
async fn registries(pool: &DbPool, cluster: &Cluster) -> BTreeSet<String> {
    let versions = profile::load(pool, cluster, None).await.ok().and_then(|loaded| loaded.profile.versions);
    versions.iter().flat_map(|v| &v.images).map(|image| registry_of(image)).collect()
}

async fn images(spec: &Previews, version: &str, trusted: &BTreeSet<String>, login: Option<(String, String)>) -> Vec<ImageCheck> {
    let checks = spec.images.iter().map(|image| {
        let (image, tag) = image_and_tag(image, version);
        let login = login.clone().filter(|_| trusted.contains(&registry_of(&image)));
        async move { registry::check(&[image], &tag, login).await }
    });
    futures::future::join_all(checks).await.into_iter().flatten().collect()
}

/// `now`: the copy that gets a newer version. `None` = a new one.
pub async fn prepare(pool: &DbPool, conn: &ClusterConn, branch: &str, wanted: Option<&str>, days: Option<i64>, now: Option<&Preview>) -> Result<Prepared, String> {
    let (cluster, client) = (&conn.cluster, &conn.client);
    let settings = setup::settings(client).await?.ok_or("Set up preview environments for this cluster first")?;
    let executor = Executor::for_cluster(pool, cluster).await?;
    let repo = repo(cluster)?;
    let branch = branches::list(&executor, repo).await?.into_iter().find(|b| b.name == branch).ok_or_else(|| format!("The branch {branch} does not exist any more"))?;
    let spec = profile::load(pool, cluster, Some(&branch.version)).await?.profile.previews.ok_or_else(|| {
        format!("{} in the branch {} has no part `previews`, which says how a copy is made", cluster.profile_path, branch.name)
    })?;

    let name = wanted.map(str::trim).filter(|name| !name.is_empty()).map_or_else(|| branch.suggested.clone(), str::to_string);
    name::check(&name)?;
    let project = now.map_or_else(|| copies::project_of(cluster), |copy| copy.project.clone());
    let namespace = now.map_or_else(|| name::namespace(&project, &name), |copy| copy.namespace.clone());
    let host = match now {
        // An address that people have must not change under them.
        Some(copy) => copy.host.clone(),
        None => name::host(spec.address.as_deref(), &settings.domain, &name)?,
    };
    let days = days.or(spec.days).unwrap_or(settings.days);
    if !(1..=MOST_DAYS).contains(&days) {
        return Err(format!("A copy lasts between 1 and {MOST_DAYS} days"));
    }

    let named: BTreeSet<String> = spec.images.iter().map(|image| registry_of(image)).collect();
    let registries: BTreeSet<String> = match named.is_empty() {
        true => BTreeSet::new(),
        false => registries(pool, cluster).await.intersection(&named).cloned().collect(),
    };
    // The keychain can ask the person, so only when it is needed.
    let login = if registries.is_empty() { None } else { registry_credentials(&cluster.id) };
    let (all, ingresses, images, room) = tokio::join!(copies::all(client), list_all::<Ingress>(client, "list web addresses"), images(&spec, &branch.version, &registries, login.clone()), limits::read(client));
    let others: Vec<Preview> = all?.into_iter().filter(|copy| copy.namespace != namespace).collect();
    let (mut problems, mut warnings) = (Vec::new(), Vec::new());
    if !name::allowed(spec.branches.as_deref(), &branch.name) {
        problems.push(format!("The project makes copies only of branches like {}", spec.branches.as_deref().unwrap_or_default()));
    }
    let taken = |ingress: &&Ingress| ingress.metadata.namespace.as_deref() != Some(&namespace) && ingress.spec.iter().flat_map(|s| s.rules.iter().flatten()).any(|r| r.host.as_deref() == Some(&host));
    if let Some(other) = ingresses?.iter().find(taken) {
        problems.push(format!("The address {host} is in use already, in the namespace {}. Choose another name.", other.metadata.namespace.as_deref().unwrap_or("?")));
    }
    if now.is_none() && within("look for the namespace", GRANT, Api::<Namespace>::all(client.clone()).get_opt(&namespace)).await?.is_some() {
        problems.push(format!("There is a namespace {namespace} already. Choose another name."));
    }
    let memory = objects::mebibytes(spec.limits.memory) * 1024 * 1024;
    let memory_others: i64 = others.iter().map(|copy| copy.memory).sum();
    let memory_most = setup::bytes(&settings);
    if memory_others + memory > memory_most {
        problems.push("All copies together would use more memory than you allowed. Remove one, or allow more in the setup.".to_string());
    }
    if others.len() as i64 + 1 > settings.copies {
        problems.push(format!("There are {} copies already, and you allowed {}", others.len(), settings.copies));
    }
    problems.extend(images.iter().filter(|i| !i.present && i.error.is_none()).map(|i| format!("{}:{} is not in the registry. Has the branch been built?", i.image, i.tag)));
    warnings.extend(images.iter().filter_map(|i| i.error.as_ref().map(|e| {
        let untrusted = if named.is_empty() || registries.contains(&registry_of(&i.image)) { "" } else { ". The saved token goes only to registries that the project's main file names" };
        format!("{}:{} could not be checked: {e}{untrusted}", i.image, i.tag)
    })));
    if spec.image_secret.is_some() && registries.is_empty() {
        problems.push("The saved registry token goes only to registries under `versions: images:` in the project's main file. None of the images of this branch is from one.".to_string());
    } else if spec.image_secret.is_some() && login.is_none() {
        problems.push("The project's file asks for image_secret, but no registry token is saved. Add it on the Deploy page.".to_string());
    }
    let free = room.ok().as_ref().and_then(limits::capacity).map(|c| c.total - c.kept);
    if now.is_none() && free.is_some_and(|free| free < memory) {
        warnings.push("The servers have less free memory than this copy may use".to_string());
    }
    let files = match spec.files.is_empty() {
        true => None,
        false => Some(files::look(&executor, repo, &branch.version, &spec.files).await?),
    };
    let mut services: Vec<String> = spec.open.iter().map(|open| format!("{} to {}:{}", open.path, open.service, open.port)).collect();
    services.dedup();
    let plan = Plan {
        name, namespace, host, days, services, memory, memory_others, memory_most, free, images, files, problems, warnings, branch,
        pods: spec.limits.pods,
        copies: others.len(),
        copies_most: settings.copies,
        shows_registry_token: spec.image_secret.is_some(),
    };
    Ok(Prepared { plan, spec, settings, registries })
}

pub fn who() -> String {
    std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_else(|_| "someone".to_string())
}

pub(super) async fn note(client: &Client, namespace: &str, notes: BTreeMap<&str, Option<String>>) -> Result<(), String> {
    let patch = json!({ "metadata": { "annotations": notes } });
    within("write on the namespace", GRANT, Api::<Namespace>::all(client.clone()).patch(namespace, &PatchParams::default(), &Patch::Merge(patch))).await.map(|_| ())
}

async fn new_namespace(client: &Client, plan: &Plan, project: &str) -> Result<(), String> {
    let until = Utc::now() + Days::days(plan.days);
    let text = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<BTreeMap<_, _>>();
    let new = Namespace {
        metadata: ObjectMeta {
            name: Some(plan.namespace.clone()),
            labels: Some(text(&[(PREVIEW, "true"), (OF, project), (POD_SECURITY, "baseline")])),
            annotations: Some(text(&[
                (NAME, &plan.name),
                (BRANCH, &plan.branch.name),
                (VERSION, &plan.branch.version),
                (HOST, &plan.host),
                (BY, &who()),
                (UNTIL, &until.to_rfc3339()),
                (TOKEN, if plan.shows_registry_token { "true" } else { "" }),
            ])),
            ..Default::default()
        },
        ..Default::default()
    };
    // Never one that is there: it could be somebody else's.
    match Api::<Namespace>::all(client.clone()).create(&PostParams::default(), &new).await {
        Err(kube::Error::Api(status)) if status.code == 409 => Err(format!("There is a namespace {} already", plan.namespace)),
        other => other.map(|_| ()).map_err(|e| explain("create the namespace", GRANT, e)),
    }
}

async fn end_steps(client: &Client, namespace: &str) -> Result<(), String> {
    let pods: Api<Pod> = Api::namespaced(client.clone(), namespace);
    let now = DeleteParams { grace_period_seconds: Some(0), ..Default::default() };
    match pods.delete(STEPS, &now).await {
        Err(kube::Error::Api(status)) if status.code == 404 => return Ok(()),
        other => other.map(|_| ()).map_err(|e| explain("end the earlier steps", GRANT, e))?,
    }
    tokio::time::timeout(GONE_WITHIN, async {
        while within("read the steps", GRANT, pods.get_opt(STEPS)).await?.is_some() {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        Ok(())
    })
    .await
    .map_err(|_| "The earlier steps did not end".to_string())?
}

/// Makes the objects of a copy. Its protection is there before its steps start. Returns the id of
/// the pod with the steps, which waits for the files of the branch.
pub async fn make(conn: &ClusterConn, prepared: &Prepared, now: Option<&Preview>) -> Result<String, String> {
    let (client, plan) = (&conn.client, &prepared.plan);
    if let Some(problem) = plan.problems.first() {
        return Err(problem.clone());
    }
    let project = now.map_or_else(|| copies::project_of(&conn.cluster), |copy| copy.project.clone());
    let place = setup::place(client, &prepared.settings).await?;
    match now {
        None => new_namespace(client, plan, &project).await?,
        Some(_) => {
            end_steps(client, &plan.namespace).await?;
            note(client, &plan.namespace, BTreeMap::from([(VERSION, Some(plan.branch.version.clone())), (PROBLEM, None), (DONE, None)])).await?;
            if plan.shows_registry_token {
                note(client, &plan.namespace, BTreeMap::from([(TOKEN, Some("true".to_string()))])).await?;
            }
        }
    }
    let made = async {
        let password = copies::password(client, &plan.namespace).await?.unwrap_or_else(random);
        let copy = NewCopy {
            namespace: &plan.namespace,
            name: &plan.name,
            project: &project,
            host: &plan.host,
            version: &plan.branch.version,
            password: &password,
            spec: &prepared.spec,
            place: &place,
            registries: &prepared.registries,
            registry: prepared.spec.image_secret.as_ref().and_then(|_| registry_credentials(&conn.cluster.id)),
        };
        for object in objects::of_copy(&copy) {
            apply(client, &object).await?;
        }
        let secrets: Api<Secret> = Api::namespaced(client.clone(), &plan.namespace);
        if within("look for the secret of the copy", GRANT, secrets.get_metadata_opt("preview")).await?.is_none() {
            apply(client, &objects::secret(&plan.namespace, &random())).await?;
        }
        let pod: Pod = serde_json::from_value(objects::steps_pod(&copy)).map_err(|e| e.to_string())?;
        let pods: Api<Pod> = Api::namespaced(client.clone(), &plan.namespace);
        let made = within("start the steps", GRANT, pods.create(&PostParams::default(), &pod)).await?;
        Ok::<String, String>(made.metadata.uid.unwrap_or_default())
    }
    .await;
    if let Err(error) = &made {
        tell(client, &plan.namespace, error).await;
    }
    made
}

/// 122 random bits, as letters and digits.
pub fn random() -> String {
    Uuid::new_v4().simple().to_string()
}

async fn tell(client: &Client, namespace: &str, error: &str) {
    let _ = note(client, namespace, BTreeMap::from([(PROBLEM, Some(error.chars().take(2000).collect()))])).await;
}

/// Waits until the pod can take the files. `false` = it ended, or a newer one took its place.
async fn waits_for_files(client: &Client, namespace: &str, uid: &str) -> Result<bool, String> {
    let pods: Api<Pod> = Api::namespaced(client.clone(), namespace);
    tokio::time::timeout(START_WITHIN, async {
        loop {
            let pod = within("read the steps", GRANT, pods.get_opt(STEPS)).await?;
            let Some(pod) = pod.filter(|p| p.metadata.uid.as_deref() == Some(uid)) else { return Ok(false) };
            match copies::steps(&pod).first().map(|s| s.status.as_str()) {
                Some("running") => return Ok(true),
                Some("pending") => tokio::time::sleep(Duration::from_secs(1)).await,
                _ => return Ok(false),
            }
        }
    })
    .await
    .map_err(|_| format!("The steps did not start in {} s", START_WITHIN.as_secs()))?
}

fn send_script(repo: &str, namespace: &str, version: &str) -> String {
    // An archive that was cut between two files unpacks without an error, so its size is compared.
    let unpack = "cat > /work/files.tar && [ \"$(($(wc -c < /work/files.tar)))\" = \"$1\" ] || { echo 'only a part arrived' >&2; exit 1; }\nmkdir -p /work/repo && tar -x -f /work/files.tar -C /work/repo && rm /work/files.tar && touch /work/.arrived";
    // A file in between: with a pipe, a failure of git would go unseen.
    let script = format!(
        "file=$(mktemp) || exit 1\ntrap 'rm -f \"$file\"' EXIT\ngit -C {repo} archive --format=tar {} > \"$file\" || exit 1\nsize=$(($(wc -c < \"$file\")))\nkubectl -n {} exec -i {STEPS} -c prepare -- sh -c {} sh \"$size\" < \"$file\"",
        shell_quote(version),
        shell_quote(namespace),
        shell_quote(unpack)
    );
    format!("sh -c {}", shell_quote(&script))
}

async fn send(pool: &DbPool, conn: &ClusterConn, plan: &Plan, uid: &str) -> Result<(), String> {
    if !waits_for_files(&conn.client, &plan.namespace, uid).await? {
        return Ok(());
    }
    // The pod tried to reach it a moment ago. Had it been down, that would have proven nothing.
    setup::wait_for_gate(&conn.client).await?;
    let executor = Executor::for_cluster(pool, &conn.cluster).await?;
    let script = send_script(&executor.path(repo(&conn.cluster)?), &plan.namespace, &plan.branch.version);
    let sent = tokio::time::timeout(SEND_WITHIN, executor.run_with_kubectl(&script)).await.map_err(|_| "Sending the files of the branch took too long".to_string())??;
    if !sent.ok {
        return Err(format!("The files of the branch could not be sent from {}: {}", executor.describe(), sent.stderr.trim()));
    }
    Ok(())
}

/// Sends the files of the branch. What goes wrong is written on the copy, so everybody sees it.
pub async fn send_files(pool: &DbPool, conn: &ClusterConn, plan: &Plan, uid: &str) {
    if let Err(error) = send(pool, conn, plan, uid).await {
        // The pod says better why it ended, for example that there are no network rules.
        if waits_for_files(&conn.client, &plan.namespace, uid).await.unwrap_or(true) {
            tell(&conn.client, &plan.namespace, &error).await;
        }
    }
}

pub async fn keep(client: &Client, copy: &Preview, days: i64, now: DateTime<Utc>) -> Result<String, String> {
    if !(1..=MOST_DAYS).contains(&days) {
        return Err(format!("A copy can be kept between 1 and {MOST_DAYS} days longer"));
    }
    if copy.state == "removing" {
        return Err("It is being removed already".to_string());
    }
    let end = copy.until.as_deref().and_then(|u| DateTime::parse_from_rfc3339(u).ok()).ok_or("It has no end date, so it stays until somebody removes it")?;
    let until = longer(end.with_timezone(&Utc), days, now).to_rfc3339();
    note(client, &copy.namespace, BTreeMap::from([(UNTIL, Some(until.clone()))])).await?;
    Ok(until)
}

/// From its end, or from now when that is over. Not more than 30 days ahead, and never earlier than
/// an end that somebody wrote by hand.
pub fn longer(until: DateTime<Utc>, days: i64, now: DateTime<Utc>) -> DateTime<Utc> {
    (until.max(now) + Days::days(days)).min(now + Days::days(MOST_DAYS)).max(until)
}

/// Whether an update would give the copy the registry token for the first time.
pub fn needs_consent(prepared: &Prepared, there: &Namespace) -> bool {
    prepared.plan.shows_registry_token && there.metadata.annotations.as_ref().and_then(|a| a.get(TOKEN)).map(String::as_str) != Some("true")
}

/// Writes on the copy that its steps succeeded, once.
pub async fn remember(client: &Client, copy: &Preview) {
    if copy.state == "ready" && !copy.remembered {
        let _ = note(client, &copy.namespace, BTreeMap::from([(DONE, Some(copy.version.clone()))])).await;
    }
}

pub async fn new_password(client: &Client, copy: &Preview) -> Result<(), String> {
    apply(client, &objects::password_rule(&copy.namespace, &copy.project, &random())).await
}

/// What the address answers, as somebody with the password sees it.
pub async fn answers(host: &str, password: &str) -> Result<String, String> {
    let http = reqwest::Client::builder().timeout(ANSWER_WITHIN).redirect(reqwest::redirect::Policy::none()).build().map_err(|e| e.to_string())?;
    let asked = http.get(format!("https://{host}/")).header("Cookie", format!("preview={password}")).send().await;
    let status = asked.map_err(|e| why_not(&e, host))?.status().as_u16();
    match status {
        404 => Err("It answers 404: the address leads nowhere yet, or the program has no start page".to_string()),
        401 | 403 => Err(format!("It answers {status}: the program itself asks for a sign-in, or the login page does not run")),
        500.. => Err(format!("It answers {status}: the program behind it does not run (yet)")),
        _ => Ok(format!("It answers ({status})")),
    }
}

fn why_not(error: &reqwest::Error, host: &str) -> String {
    let mut text = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(inner) = source {
        text = inner.to_string();
        source = inner.source();
    }
    let lower = text.to_lowercase();
    if lower.contains("certificate") {
        return format!("Its certificate is not trusted (yet): {text}");
    }
    if lower.contains("dns") || lower.contains("lookup") || lower.contains("nodename") {
        return format!("The name {host} leads nowhere: the DNS record is missing or too new");
    }
    format!("It does not answer: {text}")
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster/previews/make.rs"]
mod tests;
