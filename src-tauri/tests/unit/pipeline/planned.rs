use super::*;
#[cfg(unix)]
use crate::pipeline::executor::Executor;
#[cfg(unix)]
use crate::pipeline::preview::preview;

#[tokio::test]
async fn a_plan_is_replaced_and_only_for_the_future() {
    let pool = crate::live_tests::pool().await;
    sqlx::query("INSERT INTO clusters (id, name, access_kind, created_at) VALUES ('c', 'c', 'kubeconfig', 'x')").execute(&pool).await.unwrap();
    let later = (Utc::now() + chrono::Duration::hours(1)).to_rfc3339();
    assert!(plan(&pool, "c", "v1", "deploy", "2020-01-01T00:00:00Z").await.is_err());
    assert!(plan(&pool, "c", "$(id)", "deploy", &later).await.is_err());
    assert!(plan(&pool, "c", "v1", "step", &later).await.is_err());
    plan(&pool, "c", "v1", "deploy", &later).await.unwrap();
    plan(&pool, "c", "v2", "rollback", &later).await.unwrap();
    let all: Vec<PlannedRun> = sqlx::query_as("SELECT * FROM planned_runs").fetch_all(&pool).await.unwrap();
    assert_eq!((all.len(), all[0].version.as_str()), (1, "v2"));
    forget(&pool, &PlannedRun { at: "another time".into(), ..all[0].clone() }).await;
    assert_eq!(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM planned_runs").fetch_one(&pool).await.unwrap(), 1);
    sqlx::query("UPDATE clusters SET read_only = 1").execute(&pool).await.unwrap();
    assert!(plan(&pool, "c", "v1", "deploy", &later).await.unwrap_err().contains("read-only"));
}

/// Only git and a folder of its own.
#[cfg(unix)]
#[tokio::test]
async fn a_preview_tells_what_a_version_brings_and_what_it_takes_back() {
    let folder = std::env::temp_dir().join(format!("preview {}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).unwrap();
    let script = "git init -q -b main . && git config user.email t@example.com && git config user.name t && git config commit.gpgsign false
            echo 1 > a && git add . && git commit -qm one && git tag v1 && echo 2 > b && git add . && git commit -qm two && git tag v2 && git remote add origin \"$PWD\" && git checkout -q v1";
    let made = std::process::Command::new("sh").args(["-c", script]).current_dir(&folder).output().unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    let repo = folder.to_str().unwrap();
    let forward = preview(&Executor::Local(Default::default()), repo, "v2").await.unwrap();
    assert_eq!((forward.commits.len(), forward.commits[0].subject.as_str(), forward.files[0].path.as_str(), forward.dropped.len()), (1, "two", "b", 0));
    std::process::Command::new("git").args(["checkout", "-q", "v2"]).current_dir(&folder).output().unwrap();
    std::fs::write(folder.join("a"), "by hand").unwrap();
    let back = preview(&Executor::Local(Default::default()), repo, "v1").await.unwrap();
    assert_eq!((back.commits.len(), back.dropped.len(), back.overwritten.as_slice()), (0, 1, ["a".to_string()].as_slice()));
    assert!(preview(&Executor::Local(Default::default()), repo, "v9").await.is_err());
    std::fs::remove_dir_all(folder).unwrap();
}
