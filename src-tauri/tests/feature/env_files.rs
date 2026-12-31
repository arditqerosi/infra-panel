//! The passwords of the invented project `shop`, on a real disk.

use super::docker_server;
use crate::cluster::remote_kubectl::RemoteKubectl;
use crate::env_files::model::{FileKind, InGit, NameState};
use crate::env_files::service::{Change, Files};
use crate::env_files::{set, show};
use crate::k8s::lease;
use crate::pipeline::executor::Executor;
use crate::profile::model::SecretFolder;
use crate::ssh::shell_quote;
use k8s_openapi::api::core::v1::Namespace;
use kube::api::PostParams;
use kube::core::ObjectMeta;
use kube::Api;

const VALUE: &str = "zz-shop-secret-7291";
/// Finds `VALUE`, but not itself in the list of processes.
const PATTERN: &str = "zz-shop-secre[t]-7291";

const PROFILE: &str = "name: shop\npipeline: { lock: { namespace: panel-test, name: shop-deploy } }\nsecrets: { folder: infra/secrets, templates: infra/examples, create: infra/create.sh }\n";

async fn run(executor: &Executor, repo: &str, command: &str) -> String {
    let output = executor.run(&format!("cd {} && {{ {command}\n}}", executor.path(repo))).await.unwrap();
    assert!(output.ok, "{command}: {}", output.stderr);
    output.stdout
}

async fn make_shop(executor: &Executor, repo: &str) {
    let folder = executor.path(repo);
    let output = executor.run(&format!("rm -rf {folder} && mkdir -p {folder}/infra/secrets {folder}/infra/examples")).await.unwrap();
    assert!(output.ok, "{}", output.stderr);
    let make = format!(
        "git init -q . && printf '*.env\\n' > .gitignore && printf %s {} > infra/panel.yaml \
         && printf 'DB_USER=shop\\nDB_PASSWORD=change-me\\nDATABASE_URL=x\\nPAY_ID=\\n' > infra/examples/app.env.example \
         && printf 'MAIL_PASSWORD=change-me\\n' > infra/examples/mail.env.example \
         && printf '# keep\\nDB_USER=shop\\nDB_PASSWORD=old-1\\nDATABASE_URL=postgres://shop:old-1@db/shop\\n' > infra/secrets/app.env \
         && printf '#!/bin/sh\\n' > infra/create.sh && chmod +x infra/create.sh \
         && git add . && git -c user.name=shop -c user.email=shop@example.com commit -qm shop",
        shell_quote(PROFILE)
    );
    run(executor, repo, &make).await;
}

fn secrets() -> SecretFolder {
    SecretFolder { folder: "infra/secrets".into(), templates: Some("infra/examples".into()), create: Some("infra/create.sh".into()) }
}

async fn put(files: &Files<'_>, file: &str, name: &str, value: &str, replace: bool) -> Result<(), String> {
    let list = files.list().await.unwrap();
    let seen = &list.files.iter().find(|entry| entry.name == file).unwrap().mark;
    files.put(&Change { file, name, seen, replace }, value).await
}

/// Everything the page does, and everything it must refuse.
async fn use_the_page(executor: &Executor, repo: &str) {
    make_shop(executor, repo).await;
    let secrets = secrets();
    let files = Files { executor, repo, secrets: &secrets };

    let list = files.list().await.unwrap();
    let [app, mail] = &list.files[..] else { panic!("{list:?}") };
    assert_eq!((app.kind, app.git, mail.kind, mail.git), (FileKind::File, InGit::Ignored, FileKind::None, InGit::Ignored));
    assert_eq!(app.names.iter().map(|name| name.state).collect::<Vec<_>>(), [NameState::Same, NameState::Set, NameState::Set, NameState::Missing]);
    assert_eq!(list.create.as_deref(), Some("'./infra/create.sh'"));

    put(&files, "mail.env", "MAIL_PASSWORD", VALUE, false).await.unwrap();
    assert_eq!(files.show("mail.env", "MAIL_PASSWORD").await.unwrap(), VALUE);
    assert_eq!(files.places("app.env", "DB_PASSWORD").await.unwrap().found.len(), 1);
    let odd = r#" a=b "$(id)" 'x' \n # € "#;
    put(&files, "app.env", "DB_PASSWORD", odd, true).await.unwrap();
    assert_eq!(files.show("app.env", "DB_PASSWORD").await.unwrap(), odd);
    let long = "x".repeat(32 * 1024);
    put(&files, "app.env", "DB_PASSWORD", &long, true).await.unwrap();
    assert_eq!(files.show("app.env", "DB_PASSWORD").await.unwrap(), long);
    put(&files, "app.env", "DB_PASSWORD", "n", true).await.unwrap();
    let text = run(executor, repo, "cat infra/secrets/app.env").await;
    assert_eq!(text, "# keep\nDB_USER=shop\nDB_PASSWORD=n\nDATABASE_URL=postgres://shop:old-1@db/shop\n");
    let modes = run(executor, repo, "ls -l infra/secrets | grep -c '^-rw-------'").await;
    assert_eq!(modes.trim(), "2");

    // Looks at every process while a value is written several times.
    let watch = format!("i=0; while [ $i -lt 60 ]; do ps axww -o args 2>/dev/null | grep '{PATTERN}'; cat /proc/[0-9]*/cmdline /proc/[0-9]*/environ 2>/dev/null | tr '\\000' '\\n' | grep '{PATTERN}'; i=$((i+1)); done; echo looked");
    // It does find a value that is in a command line.
    assert_ne!(run(executor, repo, &format!("{watch} # {VALUE}")).await.trim(), "looked");
    let write = async {
        for _ in 0..6 {
            put(&files, "mail.env", "MAIL_PASSWORD", VALUE, true).await.unwrap();
        }
    };
    let (seen, ()) = tokio::join!(run(executor, repo, &watch), write);
    assert_eq!(seen.trim(), "looked");

    let before = run(executor, repo, "ls -A infra/secrets; cat infra/secrets/*.env").await;
    let refuse = |make: &'static str, undo: &'static str, why: &'static str| {
        let (files, before) = (&files, &before);
        async move {
            run(executor, repo, make).await;
            let error = put(files, "app.env", "DB_PASSWORD", VALUE, true).await.unwrap_err();
            assert!(error.contains(why) && !error.contains(VALUE), "{make}: {error}");
            run(executor, repo, undo).await;
            assert_eq!(&run(executor, repo, "ls -A infra/secrets; cat infra/secrets/*.env").await, before, "{make}");
        }
    };
    refuse(": > .gitignore", "echo '*.env' > .gitignore", "infra/secrets/*.env").await;
    refuse("echo app.env > .gitignore", "echo '*.env' > .gitignore", "infra/secrets/*.env").await;
    refuse("git add -f infra/secrets/app.env", "git rm -q --cached infra/secrets/app.env", "is in git").await;
    refuse("mv .git .hidden", "mv .hidden .git", "Git does not say").await;
    refuse("mv infra/secrets/app.env infra/real; ln -s ../real infra/secrets/app.env", "rm infra/secrets/app.env; mv infra/real infra/secrets/app.env", "is a link").await;
    if run(executor, repo, "id -u").await.trim() != "0" {
        refuse("chmod 500 infra/secrets", "chmod 700 infra/secrets", "could not be written").await;
    }
    let seen = files.list().await.unwrap().files[0].mark.clone();
    run(executor, repo, "sed -i.bak s/^DB_USER=shop/DB_USER=shoq/ infra/secrets/app.env && rm infra/secrets/app.env.bak").await;
    let change = Change { file: "app.env", name: "DB_PASSWORD", seen: &seen, replace: true };
    assert!(files.put(&change, VALUE).await.unwrap_err().contains("changed meanwhile"));

    let folder = executor.path(repo);
    assert!(executor.run(&format!("rm -rf {folder}")).await.unwrap().ok);
}

#[tokio::test]
#[ignore = "needs a server with git: PANEL_TEST_DOCKER_SSH_PORT, _KEY and _USER"]
async fn live_120_secrets_of_a_project_over_ssh() {
    let Some(server) = docker_server(&super::pool().await).await else { return };
    let executor = Executor::Ssh(Box::new(server), RemoteKubectl::File("/nowhere".into()));
    use_the_page(&executor, "~/panel test/shop").await;
}

#[tokio::test]
#[ignore = "needs a cluster (PANEL_TEST_CONTEXT); writes in the folder for temporary files"]
async fn live_121_secrets_of_a_project_on_this_machine() {
    let repo = std::env::temp_dir().join("panel-test-shop").to_string_lossy().to_string();
    let executor = Executor::Local(Default::default());
    use_the_page(&executor, &repo).await;

    // The same with the commands, which look for deploys and write the audit log.
    make_shop(&executor, &repo).await;
    let folder = std::env::temp_dir().join("panel-test-shop-app");
    let _ = std::fs::remove_dir_all(&folder);
    let pool = crate::db::init_db(folder.clone()).await.unwrap();
    let cluster = super::cluster();
    sqlx::query("INSERT INTO clusters (id, name, access_kind, kubeconfig_path, context, environment, read_only, repo_path, profile_path, created_at) VALUES ('live', 'live', 'kubeconfig', ?, ?, 'production', 0, ?, 'infra/panel.yaml', '')")
        .bind(&cluster.kubeconfig_path)
        .bind(&cluster.context)
        .bind(&repo)
        .execute(&pool)
        .await
        .unwrap();
    let secrets = secrets();
    let files = Files { executor: &executor, repo: &repo, secrets: &secrets };
    let seen = files.list().await.unwrap().files[0].mark.clone();
    let (clusters, runs) = Default::default();
    let change = Change { file: "app.env", name: "DB_PASSWORD", seen: &seen, replace: true };
    let client = super::conn().await.client.clone();
    let namespace = Namespace { metadata: ObjectMeta { name: Some(super::TEST_NAMESPACE.into()), ..Default::default() }, ..Default::default() };
    let _ = Api::all(client.clone()).create(&PostParams::default(), &namespace).await;
    let lock = lease::acquire(&client, super::TEST_NAMESPACE, "shop-deploy", "somebody").await.unwrap();
    let error = set(&pool, &clusters, &runs, "live", &change, Some(VALUE), "DB_PASSWORD").await.unwrap_err();
    assert!(error.contains("somebody deploys"), "{error}");
    lock.release().await;
    assert_eq!(show(&pool, "live", "app.env", "DB_PASSWORD").await.unwrap(), "old-1");
    set(&pool, &clusters, &runs, "live", &change, Some(VALUE), "DB_PASSWORD").await.unwrap();
    assert_eq!(show(&pool, "live", "app.env", "DB_PASSWORD").await.unwrap(), VALUE);
    assert!(set(&pool, &clusters, &runs, "live", &change, Some(VALUE), "DB_PASSWORD").await.unwrap_err().contains("changed meanwhile"));
    let seen = files.list().await.unwrap().files[0].mark.clone();
    let change = Change { file: "app.env", name: "PAY_ID", seen: &seen, replace: false };
    set(&pool, &clusters, &runs, "live", &change, None, "").await.unwrap();
    assert_eq!(files.show("app.env", "PAY_ID").await.unwrap().len(), 48);

    assert!(lease::status(&client, super::TEST_NAMESPACE, "shop-deploy").await.unwrap().is_none());
    // Before the first deploy its namespace is not there.
    std::fs::write(std::path::Path::new(&repo).join("infra/panel.yaml"), PROFILE.replace("panel-test", "panel-test-none")).unwrap();
    let seen = files.list().await.unwrap().files[0].mark.clone();
    let change = Change { file: "app.env", name: "DB_USER", seen: &seen, replace: true };
    set(&pool, &clusters, &runs, "live", &change, Some("shoq"), "DB_USER").await.unwrap();
    pool.close().await;
    let mut saved = String::new();
    for entry in std::fs::read_dir(&folder).unwrap() {
        saved += &String::from_utf8_lossy(&std::fs::read(entry.unwrap().path()).unwrap());
    }
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(saved.contains("secret replaced") && saved.contains("secret shown") && saved.contains("generated"));
    assert!(!saved.contains(VALUE) && !saved.contains("old-1"));
    std::fs::remove_dir_all(&repo).unwrap();
}
