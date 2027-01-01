use super::*;

async fn pool() -> DbPool {
    let pool = crate::live_tests::pool().await;
    sqlx::query("INSERT INTO clusters (id, name, access_kind, created_at) VALUES ('c', 'c', 'kubeconfig', 'x')").execute(&pool).await.unwrap();
    pool
}

async fn record(pool: &DbPool, id: &str, kind: &str, status: &str, steps: &[(&str, &str)]) {
    sqlx::query("INSERT INTO pipeline_runs (id, cluster_id, version, kind, status, started_at, target) VALUES (?1, 'c', 'v1', ?2, ?3, ?1, 'here')")
        .bind(id)
        .bind(kind)
        .bind(status)
        .execute(pool)
        .await
        .unwrap();
    for (position, (step, status)) in steps.iter().enumerate() {
        sqlx::query("INSERT INTO pipeline_steps (run_id, step_id, position, name, status, log) VALUES (?1, ?2, ?3, ?2, ?4, 'log of ' || ?2)")
            .bind(id)
            .bind(step)
            .bind(position as i64)
            .bind(status)
            .execute(pool)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_run_goes_on_at_its_first_step_that_is_not_done() {
    for (kind, status, steps, expected) in [
        ("deploy", "failed", vec![("checkout", "success"), ("a", "failed"), ("b", "skipped")], Some("a")),
        ("rollback", "stopped", vec![("checkout", "success"), ("a", "success"), ("b", "skipped")], Some("b")),
        ("deploy", "failed", vec![("panel-backup", "success"), ("checkout", "failed"), ("a", "skipped")], None),
        ("deploy", "failed", vec![("a", "failed"), ("b", "skipped")], None),
        ("deploy", "success", vec![("checkout", "success"), ("a", "success")], None),
        ("deploy", "running", vec![("checkout", "success"), ("a", "running")], None),
        ("step", "failed", vec![("a", "failed")], None),
    ] {
        let pool = pool().await;
        record(&pool, "1", kind, status, &steps).await;
        assert_eq!(detail(&pool, "1").await.unwrap().continue_from.as_deref(), expected, "{kind} {status} {steps:?}");
    }
}

#[tokio::test]
async fn only_the_newest_deploy_goes_on() {
    let pool = pool().await;
    let steps = [("checkout", "success"), ("a", "failed")];
    record(&pool, "1", "deploy", "failed", &steps).await;
    record(&pool, "2", "step", "success", &[("a", "success")]).await;
    assert_eq!(detail(&pool, "1").await.unwrap().continue_from.as_deref(), Some("a"));
    // From a version of the app that did not save where a run went.
    sqlx::query("UPDATE pipeline_runs SET target = NULL").execute(&pool).await.unwrap();
    assert_eq!(detail(&pool, "1").await.unwrap().continue_from, None);
    sqlx::query("UPDATE pipeline_runs SET target = 'here'").execute(&pool).await.unwrap();
    record(&pool, "3", "deploy", "failed", &steps).await;
    assert_eq!(detail(&pool, "1").await.unwrap().continue_from, None);
}

#[tokio::test]
async fn what_was_done_is_kept_with_its_log_and_named_once() {
    let pool = pool().await;
    record(&pool, "1", "deploy", "failed", &[("checkout", "success"), ("a", "success"), ("b", "failed")]).await;
    record(&pool, "2", "deploy", "failed", &[]).await;
    record(&pool, "3", "deploy", "failed", &[]).await;
    for (run, old) in [("2", "1"), ("3", "2")] {
        keep_done(&mut *pool.acquire().await.unwrap(), run, old, 2).await.unwrap();
    }
    let steps = detail(&pool, "3").await.unwrap().steps;
    assert_eq!(steps.iter().map(|s| (s.step_id.as_str(), s.position, s.status.as_str())).collect::<Vec<_>>(), [("checkout", 0, "success"), ("a", 1, "success")]);
    assert_eq!(steps[1].log.as_deref(), Some("Done in an earlier run, not repeated.\nlog of a"));
}
