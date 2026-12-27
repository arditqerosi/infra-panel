use super::*;

#[tokio::test]
async fn a_changed_schedule_starts_anew_and_a_changed_place_does_not() {
    let pool = crate::live_tests::pool().await;
    sqlx::query("INSERT INTO clusters (id, name, access_kind, created_at) VALUES ('c', 'c', 'kubeconfig', 'x')").execute(&pool).await.unwrap();
    assert_eq!(settings(&pool, "c").await.unwrap(), Settings::default());
    let mut own = Settings { schedule: Some("daily".into()), ..Default::default() };
    save(&pool, "c", &own).await.unwrap();
    sqlx::query("UPDATE cluster_backups SET since = 'long ago', error = 'e'").execute(&pool).await.unwrap();
    own.before_deploy = true;
    save(&pool, "c", &own).await.unwrap();
    let kept = state(&pool, "c").await.unwrap().unwrap();
    assert_eq!((kept.since.as_str(), kept.error.as_deref()), ("long ago", Some("e")));
    own.hour = 5;
    save(&pool, "c", &own).await.unwrap();
    let anew = state(&pool, "c").await.unwrap().unwrap();
    assert!(anew.since != "long ago" && anew.error.is_none());
    assert_eq!(settings(&pool, "c").await.unwrap(), own);
    own.hour = 24;
    assert!(save(&pool, "c", &own).await.is_err());
}
