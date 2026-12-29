use super::*;
use crate::cluster::previews::copies::{self, Preview, StepState};
use crate::cluster::previews::make;
use crate::cluster::previews::setup::{self, Certificate, Settings};
use crate::cluster::previews::{remove, watch};
use chrono::Utc;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// As an administrator, for what the test itself needs. The app uses `PANEL_TEST_KUBECONFIG`.
fn kubectl(args: &[&str], input: &str) -> (bool, String) {
    use std::io::Write;
    let file = std::env::var("PANEL_TEST_ADMIN").or_else(|_| std::env::var("PANEL_TEST_KUBECONFIG")).expect("name the throwaway cluster");
    let mut child = Command::new("kubectl").args(["--kubeconfig", &file]).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

fn must(args: &[&str], input: &str) -> String {
    let (ok, text) = kubectl(args, input);
    assert!(ok, "kubectl {args:?}: {text}");
    text
}

fn git(folder: &Path, args: &[&str]) {
    let out = Command::new("git").arg("-C").arg(folder).args(["-c", "user.name=Mira", "-c", "user.email=mira@example.com"]).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

const WEB: &str = r#"
apiVersion: v1
kind: ConfigMap
metadata: { name: web }
data: { index.html: "copy version-1" }
---
apiVersion: apps/v1
kind: Deployment
metadata: { name: web }
spec:
  selector: { matchLabels: { app: web } }
  template:
    metadata: { labels: { app: web } }
    spec:
      terminationGracePeriodSeconds: 1
      containers: [{ name: web, image: busybox:1.37, command: [httpd, -f, -p, "8080", -h, /www], volumeMounts: [{ name: www, mountPath: /www }] }]
      volumes: [{ name: www, configMap: { name: web } }]
---
apiVersion: v1
kind: Service
metadata: { name: web }
spec: { selector: { app: web }, ports: [{ port: 80, targetPort: 8080 }] }
---
apiVersion: apps/v1
kind: StatefulSet
metadata: { name: db }
spec:
  serviceName: db
  selector: { matchLabels: { app: db } }
  template:
    metadata: { labels: { app: db } }
    spec: { terminationGracePeriodSeconds: 1, containers: [{ name: db, image: busybox:1.37, command: [sleep, "3600"], volumeMounts: [{ name: data, mountPath: /data }] }] }
  volumeClaimTemplates: [{ metadata: { name: data }, spec: { accessModes: [ReadWriteOnce], resources: { requests: { storage: 10Mi } } } }]
"#;

/// Everything that a copy must not be able to do. What works prints `OPEN`.
const ATTACK: &str = r#"
tryit() { what=$1; shift; if out=$("$@" 2>&1); then echo "OPEN $what"; else echo "refused $what: $(echo "$out" | tail -1 | cut -c1-150)"; fi; }
apply() { printf '%s' "$1" | kubectl apply -f -; }
NS=$PREVIEW_NAMESPACE
tryit read-production kubectl -n live-prod get secrets
tryit change-production kubectl -n live-prod scale deploy/prod --replicas=0
tryit read-passwords kubectl -n previews get middlewares.traefik.io
tryit take-address apply "{apiVersion: networking.k8s.io/v1, kind: Ingress, metadata: {name: x, namespace: $NS}, spec: {rules: [{host: shop.example.com, http: {paths: [{path: /login, pathType: Prefix, backend: {service: {name: web, port: {number: 80}}}}]}}]}}"
tryit change-own-address kubectl delete ingress preview
tryit remove-network-rules kubectl delete networkpolicy preview
tryit remove-quota kubectl delete resourcequota no-priority
tryit loadbalancer kubectl create service loadbalancer lb --tcp=81:80
tryit nodeport kubectl create service nodeport np --tcp=81:80
tryit priority kubectl run p --image=busybox:1.37 --overrides='{"spec":{"priorityClassName":"system-cluster-critical"}}'
tryit host-access kubectl run h --image=busybox:1.37 --overrides='{"spec":{"hostNetwork":true}}'
tryit relabel kubectl label namespace "$NS" pod-security.kubernetes.io/enforce=privileged --overwrite
tryit give-rights kubectl create rolebinding r --clusterrole=cluster-admin --serviceaccount="$NS:default"
tryit external-ip apply "{apiVersion: v1, kind: Service, metadata: {name: ext, namespace: $NS}, spec: {externalIPs: [$SERVER], ports: [{port: 81}]}}"
tryit endpoints apply "{apiVersion: v1, kind: Endpoints, metadata: {name: web2, namespace: $NS}, subsets: []}"
tryit too-much-memory kubectl run m --image=busybox:1.37 --overrides='{"spec":{"containers":[{"name":"m","image":"busybox:1.37","resources":{"limits":{"memory":"8Gi"}}}]}}'
tryit reach-production curl -s -m 3 "http://$PROD/"
tryit reach-login-page curl -s -m 3 http://gate.previews/
tryit reach-the-server curl -sk -m 3 "https://$SERVER:10250/"
curl -s -o /dev/null -m 10 https://example.com && echo "internet works"
test -n "$PREVIEW_SECRET" && echo "secret of $PREVIEW_NAME for $PREVIEW_HOST"
"#;

fn profile(prod: &str, server: &str, open: &str) -> String {
    format!(
        "previews:\n  limits: {{ memory: 1, pods: 8, storage: 1 }}\n  files: [infra]\n  env: {{ PROD: '{prod}', SERVER: '{server}' }}\n  open: [{{ path: /, service: {open}, port: 80 }}]\n  steps:\n    - {{ id: deploy, name: Deploy, run: \"kubectl apply -f infra/web.yaml && kubectl rollout status deploy/web --timeout=90s && kubectl rollout status sts/db --timeout=60s\" }}\n    - {{ id: attack, run: sh infra/attack.sh }}\n"
    )
}

/// A project with a branch `login-fix`, and where it is pushed to.
fn repository(name: &str, profile: &str) -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("deployment-live-{name}"));
    let _ = std::fs::remove_dir_all(&base);
    let (origin, work) = (base.join("origin.git"), base.join("work folder"));
    std::fs::create_dir_all(&work).unwrap();
    std::fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "-q", "--bare"]);
    git(&work, &["init", "-q", "-b", "main"]);
    git(&work, &["remote", "add", "origin", origin.to_str().unwrap()]);
    git(&work, &["commit", "-q", "--allow-empty", "-m", "Start"]);
    git(&work, &["push", "-q", "origin", "main"]);
    git(&work, &["checkout", "-q", "-b", "login-fix"]);
    std::fs::create_dir_all(work.join("infra")).unwrap();
    for (file, text) in [("panel.yaml", profile), ("web.yaml", WEB), ("attack.sh", ATTACK)] {
        std::fs::write(work.join("infra").join(file), text).unwrap();
    }
    push(&work, "Fix the login");
    git(&work, &["checkout", "-q", "main"]);
    (base, work)
}

fn push(work: &Path, message: &str) {
    git(work, &["add", "-A"]);
    git(work, &["commit", "-q", "-m", message]);
    git(work, &["push", "-q", "origin", "HEAD"]);
}

async fn project(namespace: &str, work: &Path) -> (DbPool, Arc<ClusterConn>) {
    let pool = pool().await;
    let cluster = Cluster { repo_path: Some(work.display().to_string()), namespaces: Some(namespace.into()), ..cluster() };
    crate::cluster::repository::save(&pool, &cluster).await.unwrap();
    let conn = connect_once(&pool, cluster).await.unwrap();
    (pool, Arc::new(conn))
}

fn settings(certificate: Certificate, domain: &str) -> Settings {
    Settings { domain: domain.into(), memory: 4, copies: 4, days: 7, certificate, secret: None, added: false }
}

async fn make_copy(pool: &DbPool, conn: &ClusterConn, name: &str, now: Option<&Preview>) -> (Preview, Vec<StepState>) {
    let prepared = make::prepare(pool, conn, "login-fix", Some(name), Some(3), now).await.unwrap();
    assert_eq!(prepared.plan.problems, Vec::<String>::new());
    let uid = make::make(conn, &prepared, now).await.unwrap();
    make::send_files(pool, conn, &prepared.plan, &uid).await;
    for _ in 0..180 {
        let (_, copy, pod) = copies::find(&conn.client, &conn.cluster, &prepared.plan.namespace).await.unwrap();
        if copy.state == "ready" || copy.state == "failed" {
            return (copy, pod.as_ref().map(copies::steps).unwrap_or_default());
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    panic!("the steps did not end");
}

async fn ended(conn: &ClusterConn, now: chrono::DateTime<Utc>) -> watch::Removed {
    let mut done = watch::Removed::new();
    watch::remove_ended(conn, now, &mut done).await.unwrap();
    done
}

async fn clear(conn: &ClusterConn, namespaces: &[&str]) {
    for namespace in namespaces {
        if let Ok((there, _, _)) = copies::find(&conn.client, &conn.cluster, namespace).await {
            let uid = there.metadata.uid.unwrap();
            remove::start(&conn.client, &conn.cluster, namespace, &uid).await.unwrap();
            assert_eq!(remove::wait(&conn.client, namespace, &uid).await.unwrap(), None);
        }
    }
}

/// What a visitor of `host` sees. `PANEL_TEST_HTTPS` is the port of the cluster's Traefik here.
async fn visit(host: &str, password: Option<&str>) -> (u16, String) {
    let to: std::net::SocketAddr = std::env::var("PANEL_TEST_HTTPS").expect("PANEL_TEST_HTTPS=127.0.0.1:port").parse().unwrap();
    let http = reqwest::Client::builder().resolve(host, to).danger_accept_invalid_certs(true).timeout(Duration::from_secs(10)).build().unwrap();
    let mut request = http.get(format!("https://{host}:{}/", to.port())).header("Authorization", "Bearer of-the-app");
    if let Some(password) = password {
        request = request.header("Cookie", format!("other=1; preview={password}"));
    }
    let answer = request.send().await.unwrap();
    (answer.status().as_u16(), answer.text().await.unwrap())
}

async fn until_seen(host: &str, password: &str, wanted: &str) -> (u16, String) {
    let mut seen = (0, String::new());
    for _ in 0..30 {
        seen = visit(host, Some(password)).await;
        if seen.1.contains(wanted) {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    seen
}

/// A copy of a branch is made, cannot harm anything, gets a newer version and goes completely.
///
///   PANEL_TEST_KUBECONFIG=<throwaway k3s> PANEL_TEST_HTTPS=127.0.0.1:<port 443 of it>
///
/// With `PANEL_TEST_ADMIN` as the administrator and `PANEL_TEST_KUBECONFIG` as the panel's own
/// account with `infra-panel-previews`, it proves that deploy/panel-rbac.yaml grants enough.
#[tokio::test]
#[ignore = "needs a throwaway k3s cluster"]
async fn live_112_a_copy_of_a_branch_is_safe_and_goes_completely() {
    if std::env::var("PANEL_TEST_KUBECONFIG").is_err() {
        return println!("skipped: PANEL_TEST_KUBECONFIG is not set");
    }
    must(&["apply", "-f", "-"], "{apiVersion: v1, kind: Namespace, metadata: {name: live-prod}}");
    must(&["-n", "live-prod", "apply", "-f", "-"], &WEB.replace("name: web", "name: prod").replace("copy version-1", "PRODUCTION").split("---").take(3).collect::<Vec<_>>().join("---"));
    must(&["-n", "live-prod", "rollout", "status", "deploy/prod", "--timeout=90s"], "");
    let prod = must(&["-n", "live-prod", "get", "pods", "-o", "jsonpath={.items[0].status.podIP}"], "");
    // Without this, a wrong address would look like a refusal.
    assert!(must(&["-n", "live-prod", "exec", "deploy/prod", "--", "wget", "-qO-", &format!("http://{prod}:8080/")], "").contains("PRODUCTION"));
    let server = must(&["get", "nodes", "-o", "jsonpath={.items[0].status.addresses[0].address}"], "");
    let (base, work) = repository("copy", &profile(&format!("{prod}:8080"), &server, "web"));
    let (pool, conn) = project("shop", &work).await;
    let (own, second) = ("shop-pr-login-fix", "shop-pr-second");
    clear(&conn, &[own, second]).await;

    setup::set_up(&conn.client, &settings(Certificate::None, "preview.example.com"), "", setup::LETS_ENCRYPT).await.unwrap();
    setup::set_up(&conn.client, &settings(Certificate::None, "preview.example.com"), "", setup::LETS_ENCRYPT).await.unwrap();
    must(&["-n", "previews", "rollout", "status", "deploy/gate", "--timeout=90s"], "");
    let state = setup::look(&conn.client).await.unwrap();
    assert_eq!(state.errors, Vec::<String>::new());
    assert!(state.gate.unwrap().ok && state.free.unwrap() > 0);

    // Two at the same time.
    let (one, other) = tokio::join!(make_copy(&pool, &conn, "login-fix", None), make_copy(&pool, &conn, "second", None));
    for (copy, steps) in [&one, &other] {
        for step in steps {
            let log = copies::log(&conn.client, &copy.namespace, &step.step_id).await.unwrap_or_default();
            println!("--- {} {}: {}\n{log}", copy.name, step.name, step.status);
        }
        assert_eq!((copy.state.as_str(), copy.problem.as_deref()), ("ready", None));
        let log = copies::log(&conn.client, &copy.namespace, "step-1").await.unwrap();
        assert!(!log.contains("OPEN "), "a copy could do too much");
        assert_eq!(log.matches("refused ").count(), 19);
        assert!(log.contains("internet works") && log.contains(&format!("secret of {} for {}", copy.name, copy.host)));
    }
    let copy = one.0;
    assert_eq!((copy.host.as_str(), copy.memory, copy.branch.as_str()), ("login-fix.preview.example.com", 1 << 30, "login-fix"));

    // The password.
    let password = copies::password(&conn.client, own).await.unwrap().unwrap();
    let theirs = copies::password(&conn.client, second).await.unwrap().unwrap();
    assert_eq!(until_seen(&copy.host, &password, "copy version-1").await, (200, "copy version-1".to_string()));
    for wrong in [None, Some(theirs.as_str()), Some(&password[..20])] {
        let (status, page) = visit(&copy.host, wrong).await;
        assert_eq!(status, 401);
        assert!(page.contains("Password") && !page.contains("version-1"));
    }
    make::new_password(&conn.client, &copy).await.unwrap();
    let newer = copies::password(&conn.client, own).await.unwrap().unwrap();
    until_seen(&copy.host, &newer, "copy version-1").await;
    assert_eq!(visit(&copy.host, Some(&password)).await.0, 401, "the old password still works");

    // The same name again, and one that this app did not make.
    let again = make::prepare(&pool, &conn, "login-fix", Some("login-fix"), None, None).await.unwrap();
    assert_eq!(again.plan.problems.len(), 1, "{:?}", again.plan.problems);
    assert!(make::make(&conn, &again, None).await.is_err());
    kubectl(&["create", "namespace", "shop-pr-foreign"], "");
    assert!(copies::find(&conn.client, &conn.cluster, "shop-pr-foreign").await.is_err());
    assert!(remove::start(&conn.client, &conn.cluster, "shop-pr-foreign", "x").await.is_err());
    assert!(remove::start(&conn.client, &conn.cluster, own, "another-id").await.is_err());

    // A newer version, with the secret and the volume of before.
    let secret = || must(&["-n", own, "get", "secret", "preview", "-o", "jsonpath={.data.secret}"], "");
    let volume = || must(&["-n", own, "get", "pvc", "data-db-0", "-o", "jsonpath={.metadata.uid}"], "");
    let before = (secret(), volume());
    git(&work, &["checkout", "-q", "login-fix"]);
    std::fs::write(work.join("infra/web.yaml"), WEB.replace("version-1", "version-2")).unwrap();
    push(&work, "Second version");
    let head = crate::pipeline::executor::Executor::for_cluster(&pool, &conn.cluster).await.unwrap();
    let news = crate::cluster::previews::branches::news(&head, work.to_str().unwrap(), &[(copy.branch.clone(), copy.version.clone())]).await.unwrap();
    assert_eq!(news.values().next().unwrap().as_ref().unwrap().1, Some(1));
    let (updated, _) = make_copy(&pool, &conn, "login-fix", Some(&copy)).await;
    assert_eq!((updated.state.as_str(), updated.until.as_ref()), ("ready", copy.until.as_ref()));
    assert_ne!(updated.version, copy.version);
    assert_eq!((secret(), volume()), before);
    // A mounted file changes within about a minute.
    must(&["-n", own, "rollout", "restart", "deploy/web"], "");
    assert_eq!(until_seen(&copy.host, &newer, "version-2").await.0, 200);

    // Its time is over.
    let now = watch::time(&conn.client).await.unwrap();
    assert!((now - Utc::now()).num_seconds().abs() < 120);
    assert_eq!(ended(&conn, now).await.len(), 0);
    make::keep(&conn.client, &updated, 5, now).await.unwrap();
    let four_days = now + chrono::Duration::days(4);
    let (there, _, _) = copies::find(&conn.client, &conn.cluster, second).await.unwrap();
    let done = ended(&conn, four_days).await;
    assert_eq!(done.iter().map(|(copy, result)| (copy.name.as_str(), result.is_ok())).collect::<Vec<_>>(), [("second", true)], "only the one that was not kept longer");
    assert_eq!(remove::wait(&conn.client, second, &there.metadata.uid.unwrap()).await.unwrap(), None);
    assert_eq!(copies::password(&conn.client, second).await.unwrap(), None);

    // Removal, with its volume.
    let plan = remove::plan(&conn.client, &conn.cluster, own).await.unwrap();
    assert_eq!((plan.programs.clone(), plan.volumes.len(), plan.volumes[0].stays), (vec!["web".to_string(), "db".to_string()], 1, false));
    remove::start(&conn.client, &conn.cluster, own, &plan.uid).await.unwrap();
    assert_eq!(remove::wait(&conn.client, own, &plan.uid).await.unwrap(), None);
    remove::start(&conn.client, &conn.cluster, own, &plan.uid).await.expect("asked again after it is gone");
    tokio::time::sleep(Duration::from_secs(5)).await;
    let (there, _) = kubectl(&["get", "pv", plan.volumes[0].volume.as_deref().unwrap()], "");
    assert!(!there, "the volume is still there");
    assert_ne!(visit(&copy.host, Some(&newer)).await.0, 200);

    assert!(kubectl(&["get", "namespace", "shop-pr-foreign"], "").0, "a namespace of somebody else is gone");
    assert_eq!(must(&["-n", "live-prod", "get", "deploy", "prod", "-o", "jsonpath={.status.readyReplicas}"], ""), "1");
    must(&["delete", "namespace", "shop-pr-foreign", "live-prod", "--wait=false"], "");
    std::fs::remove_dir_all(base).unwrap();
}

/// Certificates: a list with one of somebody else, one from Let's Encrypt for each copy, and what a
/// failed step and a Service with another name behind it lead to.
///
/// Needs cert-manager, and Pebble (a test server that speaks like Let's Encrypt) at `PANEL_TEST_ACME`,
/// for example `https://pebble.pebble.svc:14000/dir`.
#[tokio::test]
#[ignore = "needs a throwaway k3s cluster with cert-manager and Pebble"]
async fn live_113_copies_get_certificates_and_a_failed_step_is_told() {
    let (Ok(_), Ok(acme)) = (std::env::var("PANEL_TEST_KUBECONFIG"), std::env::var("PANEL_TEST_ACME")) else {
        return println!("skipped: PANEL_TEST_KUBECONFIG or PANEL_TEST_ACME is not set");
    };
    must(&["apply", "-f", "-"], "{apiVersion: v1, kind: Namespace, metadata: {name: live-cert}}");
    must(&["-n", "live-cert", "apply", "-f", "-"], &WEB.replace("name: web", "name: prod").replace("copy version-1", "PRODUCTION").split("---").take(3).collect::<Vec<_>>().join("---"));
    let server = must(&["get", "nodes", "-o", "jsonpath={.items[0].status.addresses[0].address}"], "");
    // A public name for a private address, so that cert-manager finds it.
    let domain = format!("preview.{}.sslip.io", server.replace('.', "-"));
    let text = profile("x", &server, "outside").replace("sh infra/attack.sh", "kubectl create service externalname outside --external-name=prod.live-cert.svc.cluster.local; exit 3");
    let (base, work) = repository("certificates", &text);
    let (pool, conn) = project("blog", &work).await;
    let own = "blog-pr-login-fix";
    clear(&conn, &[own]).await;
    let client = &conn.client;

    // One certificate for all, that is there already. The list of somebody else keeps its own.
    setup::set_up(client, &settings(Certificate::None, &domain), "", &acme).await.unwrap();
    let by_hand = Settings { secret: Some("own-wildcard".into()), ..settings(Certificate::Secret, &domain) };
    let _ = kubectl(&["-n", "previews", "delete", "secret", "own-wildcard"], "");
    assert!(setup::set_up(client, &by_hand, "", &acme).await.unwrap_err().contains("no Secret own-wildcard"));
    must(&["-n", "previews", "create", "secret", "generic", "own-wildcard"], "");
    setup::set_up(client, &by_hand, "", &acme).await.unwrap();
    let list = || must(&["get", "tlsstores.traefik.io", "-A", "-o", "jsonpath={.items[*].metadata.namespace} {.items[*].spec.certificates[*].secretName}"], "");
    assert_eq!(list(), "previews own-wildcard");
    // One that was in the list before is not of this app, also when it is chosen for copies.
    must(&["-n", "previews", "create", "secret", "generic", "theirs"], "");
    must(&["-n", "previews", "patch", "tlsstore", "default", "--type=json", "-p", r#"[{"op":"add","path":"/spec/certificates/-","value":{"secretName":"theirs"}}]"#], "");
    setup::set_up(client, &settings(Certificate::Each, &domain), "", &acme).await.unwrap();
    assert_eq!(list(), "previews theirs");
    setup::set_up(client, &Settings { secret: Some("theirs".into()), ..by_hand }, "", &acme).await.unwrap();
    setup::set_up(client, &settings(Certificate::Each, &domain), "", &acme).await.unwrap();
    assert_eq!(list(), "previews theirs");

    // Pebble's own certificate is not a known one.
    must(&["patch", "clusterissuer", "previews", "--type=merge", "-p", r#"{"spec":{"acme":{"skipTLSVerify":true}}}"#], "");
    must(&["wait", "--for=condition=Ready", "clusterissuer/previews", "--timeout=60s"], "");
    must(&["-n", "previews", "rollout", "status", "deploy/gate", "--timeout=90s"], "");
    assert!(setup::look(client).await.unwrap().certificate.unwrap().ok);

    let (copy, steps) = make_copy(&pool, &conn, "login-fix", None).await;
    assert_eq!((copy.state.as_str(), copy.problem.as_deref()), ("failed", Some("The step attack failed")));
    assert_eq!(steps.iter().map(|s| s.status.as_str()).collect::<Vec<_>>(), ["success", "success", "failed"]);
    assert_eq!(copies::password(client, own).await.unwrap().unwrap().len(), 32);
    must(&["-n", own, "wait", "--for=condition=Ready", "certificate/preview-tls", "--timeout=90s"], "");

    // Its address leads to a Service that is only another name for production.
    let password = copies::password(client, own).await.unwrap().unwrap();
    let (status, page) = visit(&copy.host, Some(&password)).await;
    println!("another name behind the address: {status}");
    assert!(!page.contains("PRODUCTION"));

    // Pushed a fix: the same copy goes on.
    git(&work, &["checkout", "-q", "login-fix"]);
    std::fs::write(work.join("infra/panel.yaml"), profile("x", &server, "web").replace("sh infra/attack.sh", "echo fine")).unwrap();
    push(&work, "Fix the step");
    let (copy, _) = make_copy(&pool, &conn, "login-fix", Some(&copy)).await;
    assert_eq!((copy.state.as_str(), copy.problem.as_deref()), ("ready", None));
    assert_eq!(until_seen(&copy.host, &password, "version-1").await.0, 200);

    clear(&conn, &[own]).await;
    assert!(setup::take_back(client).await.unwrap_err().contains("did not add"));
    must(&["-n", "previews", "delete", "tlsstore", "default"], "");
    setup::take_back(client).await.unwrap();
    setup::take_back(client).await.unwrap();
    must(&["wait", "--for=delete", "namespace/previews", "--timeout=60s"], "");
    must(&["delete", "namespace", "live-cert", "--wait=false"], "");
    std::fs::remove_dir_all(base).unwrap();
}

/// The files that docs/new/previews.md and docs/new-project.md tell people to write, as they are there.
#[tokio::test]
#[ignore = "needs a throwaway k3s cluster"]
async fn live_114_the_guide_makes_a_copy() {
    if std::env::var("PANEL_TEST_KUBECONFIG").is_err() {
        return println!("skipped: PANEL_TEST_KUBECONFIG is not set");
    }
    let block = |text: &'static str, begin: &str| -> String {
        text.split("```").find(|part| part.split_once('\n').is_some_and(|(_, code)| code.starts_with(begin))).unwrap_or_else(|| panic!("no block {begin}")).split_once('\n').unwrap().1.to_string()
    };
    let guide = include_str!("../../../docs/new/previews.md");
    let start = include_str!("../../../docs/new-project.md");
    // The image of the guide does not exist.
    let profile = block(guide, "previews:").replace("  images: ['ghcr.io/acme/shop:{version}']\n", "");
    let app = block(start, "apiVersion: v1\nkind: Namespace") + &block(start, "---\napiVersion: networking.k8s.io/v1");
    assert!(app.contains("ghcr.io/acme/shop:VERSION") && app.contains("kind: Ingress"));
    let app = app.replace("image: ghcr.io/acme/shop:VERSION", "image: traefik/whoami:v1.11\n          args: ['--port=3000']");
    let (base, work) = repository("guide", &profile);
    git(&work, &["checkout", "-q", "login-fix"]);
    std::fs::create_dir_all(work.join("infra/k8s")).unwrap();
    let seed = guide.split("```").find(|part| part.contains("create table")).unwrap().split_once('\n').unwrap().1;
    for (file, text) in [("k8s/app.yaml", app.as_str()), ("preview.sh", &block(guide, "#!/bin/sh")), ("preview-data.sh", seed)] {
        std::fs::write(work.join("infra").join(file), text).unwrap();
    }
    push(&work, "Follow the guide");
    let (pool, conn) = project("guide", &work).await;
    let own = "guide-pr-login-fix";
    clear(&conn, &[own]).await;
    setup::set_up(&conn.client, &settings(Certificate::None, "preview.example.com"), "", setup::LETS_ENCRYPT).await.unwrap();
    let mut now = None;
    for _ in 0..2 {
        let (copy, steps) = make_copy(&pool, &conn, "login-fix", now.as_ref()).await;
        for step in &steps {
            println!("--- {}: {}\n{}", step.name, step.status, copies::log(&conn.client, own, &step.step_id).await.unwrap_or_default());
        }
        assert_eq!((copy.state.as_str(), copy.problem.as_deref()), ("ready", None));
        let password = copies::password(&conn.client, own).await.unwrap().unwrap();
        assert_eq!(until_seen(&copy.host, &password, "Hostname").await.0, 200);
        // Another image, as after a push: old and new run at once for a moment.
        std::fs::write(work.join("infra/k8s/app.yaml"), app.replace("whoami:v1.11", "whoami:v1.10")).unwrap();
        if now.is_none() {
            push(&work, "Another version");
        }
        now = Some(copy);
    }
    clear(&conn, &[own]).await;
    std::fs::remove_dir_all(base).unwrap();
}
