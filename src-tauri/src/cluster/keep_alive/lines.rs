//! The new database, as lines for the project's repository. Written for CloudNativePG 1.31.

use super::source::{Database, Source};

pub const OPERATOR: &str = "1.31.0";
const OLDEST: u32 = 15;
pub const NEWEST: u32 = 19;
/// Longer names are refused by the operator.
const LONGEST: usize = 50;
const ENDING: &str = "-copies";
const GIB: i64 = 1 << 30;

/// Two copies of the operator: with one, a database whose main copy was on the same server is away
/// until Kubernetes started the operator elsewhere.
pub fn install() -> String {
    let release = OPERATOR.rsplit_once('.').map_or(OPERATOR, |(release, _)| release);
    format!(
        "kubectl apply --server-side -f https://raw.githubusercontent.com/cloudnative-pg/cloudnative-pg/release-{release}/releases/cnpg-{OPERATOR}.yaml\n{}",
        scale()
    )
}

pub fn scale() -> String {
    "kubectl -n cnpg-system scale deployment cnpg-controller-manager --replicas=2".to_string()
}

pub fn name_for(workload: &str) -> String {
    let short: String = workload.chars().take(LONGEST - ENDING.len()).collect();
    format!("{}{ENDING}", short.trim_end_matches(['-', '.']))
}

pub struct Old<'a> {
    pub namespace: &'a str,
    pub workload: &'a str,
    pub source: &'a Source,
    /// The service in front of it, and its port.
    pub host: Option<(&'a str, i32)>,
    /// Name and key of the secret with its password.
    pub password: Option<(&'a str, &'a str)>,
    pub size: Option<i64>,
    pub class: Option<&'a str>,
}

fn quoted(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_default()
}

/// The operator does not bring along the user that the old database was made with. `postgres` is
/// there anyway. Any other one has to be named, or what belongs to it cannot be read in.
fn owner(source: &Source) -> Option<(&str, Option<&Database>)> {
    let user = source.first_user.as_str();
    (user != "postgres").then(|| (user, source.moved().find(|d| d.owner == user)))
}

/// A new database sorts text in another way unless it is told.
fn sorting(database: &Database) -> String {
    let mut text = format!("      encoding: {}\n      localeCollate: {}\n      localeCType: {}\n", quoted(&database.encoding), quoted(&database.collate), quoted(&database.ctype));
    match database.provider.as_str() {
        "i" => text += &format!("      localeProvider: icu\n      icuLocale: {}\n", quoted(&database.locale)),
        "b" => text += &format!("      localeProvider: builtin\n      builtinLocale: {}\n", quoted(&database.locale)),
        _ => {}
    }
    text
}

fn size(old: &Old) -> i64 {
    // The copy that is read in lies next to the new data for a while.
    let needed = (old.source.bytes * 3 + GIB - 1) / GIB;
    let had = old.size.map_or(1, |size| (size + GIB - 1) / GIB);
    needed.max(had).max(1)
}

pub fn cluster(old: &Old) -> String {
    let source = old.source;
    let name = name_for(old.workload);
    let missing = source.not_in_the_image();
    let mut text = String::new();
    if !missing.is_empty() {
        text += &format!("# This image does not have: {}. Build one of your own on it.\n", missing.join(", "));
    }
    text += &format!("apiVersion: postgresql.cnpg.io/v1\nkind: Cluster\nmetadata:\n  name: {name}\n  namespace: {}\nspec:\n  instances: 3\n", old.namespace);
    text += &format!("  imageName: ghcr.io/cloudnative-pg/postgresql:{}-standard-trixie\n", source.major.max(OLDEST));
    text += "  # A write counts once a second server has it.\n  postgresql:\n    synchronous:\n      method: any\n      number: 1\n";
    if !missing.is_empty() && !source.libraries.is_empty() {
        text += &format!("    shared_preload_libraries: [{}]\n", source.libraries.iter().map(|l| quoted(l)).collect::<Vec<_>>().join(", "));
    }
    text += "  # Each copy on a server of its own.\n  affinity:\n    podAntiAffinityType: required\n    topologyKey: kubernetes.io/hostname\n";
    text += &format!("  storage:\n    size: {}Gi\n", size(old));
    if let Some(class) = old.class {
        text += &format!("    storageClass: {class}\n");
    }
    if source.first_user == "postgres" {
        text += "  enableSuperuserAccess: true\n";
    }
    text += "  bootstrap:\n    initdb:\n";
    if let Some((user, database)) = owner(source) {
        text += &format!("      database: {}\n      owner: {}\n", quoted(database.map_or(user, |d| &d.name)), quoted(user));
        text += &database.map(sorting).unwrap_or_default();
    }
    text += "      import:\n        type: monolith\n        databases: [\"*\"]\n        roles: [\"*\"]\n        source:\n          externalCluster: old\n";
    let (host, port) = old.host.unwrap_or(("THE-SERVICE-OF-THE-OLD-DATABASE", 5432));
    let (secret, key) = old.password.unwrap_or(("THE-SECRET-WITH-ITS-PASSWORD", "password"));
    let login = source.databases.iter().find(|d| d.name == "postgres").or(source.databases.first()).map_or("postgres", |d| &d.name);
    text += &format!("  externalClusters:\n    - name: old\n      connectionParameters:\n        host: {host}\n        port: \"{port}\"\n        user: {}\n        dbname: {}\n", quoted(&source.user), quoted(login));
    text += &format!("      password:\n        name: {secret}\n        key: {key}\n");
    text
}

/// The secret that the operator makes, with the password that the apps need from then on.
pub fn new_secret(source: &Source, name: &str) -> String {
    format!("{name}-{}", if source.first_user == "postgres" { "superuser" } else { "app" })
}

/// What has to be solved before the lines work.
pub fn problems(old: &Old) -> Vec<String> {
    let source = old.source;
    let missing = source.not_in_the_image();
    [
        source.in_postgres.then(|| "Data is in the database called \"postgres\". The operator does not bring that one along: move its tables to a database of their own first.".to_string()),
        (source.major > NEWEST).then(|| format!("PostgreSQL {} is newer than what the operator {OPERATOR} supports.", source.major)),
        (!missing.is_empty()).then(|| format!("The image of the operator does not have {}. You need an image of your own, built on it, in the lines below.", missing.join(", "))),
        old.host.is_none().then(|| "No service in front of the database was found. Put its name into the lines.".to_string()),
        old.password.is_none().then(|| "Its password does not come from a secret that this app can see. Put it into one, and its name and key into the lines.".to_string()),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// What will be different afterwards.
pub fn changes(source: &Source) -> Vec<String> {
    [
        (source.major < OLDEST).then(|| format!("PostgreSQL becomes {OLDEST}, from {}: the operator does not support the old one. Test your apps with it first.", source.major)),
        (source.first_user != "postgres").then(|| format!("The user {} is no administrator of the database any more. An app that adds extensions by itself needs the change made for it.", source.first_user)),
    ]
    .into_iter()
    .flatten()
    .collect()
}
