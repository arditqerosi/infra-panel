use super::*;
use crate::live_tests::pool;

fn chart(created: &str) -> Chart {
    let version = ChartVersion { version: "1.0.0".into(), created: Some(created.into()), ..Default::default() };
    Chart { name: "shop".into(), versions: vec![version], ..Default::default() }
}

#[tokio::test]
async fn a_failed_look_keeps_what_was_known() {
    let pool = pool().await;
    repository::migrate(&pool).await.unwrap();
    repository::insert(&pool, "a", "https://charts.example.com", None).await.unwrap();
    assert!(is_due(&repository::list(&pool).await.unwrap()[0]));

    repository::looked(&pool, "a", &Ok(vec![chart("2020-01-02T03:04:05Z")])).await.unwrap();
    let source = repository::list(&pool).await.unwrap().remove(0);
    assert!(!is_due(&source));
    assert!(view(source).quiet, "nothing new since 2020");

    repository::looked(&pool, "a", &Err("It did not answer in time".into())).await.unwrap();
    let source = repository::find(&pool, "https://charts.example.com").await.unwrap().unwrap();
    assert!(source.looked_at.is_some() && !is_due(&source), "tried again in ten minutes, not at once");
    let seen = view(source);
    assert_eq!((seen.charts.len(), seen.error.as_deref()), (1, Some("It did not answer in time")));

    remove(&pool, "a").await.unwrap();
    assert!(repository::list(&pool).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_half_sign_in_is_refused_before_anything_is_asked() {
    let pool = pool().await;
    for (user, password) in [("me", ""), ("", "hunter2")] {
        assert!(add(&pool, "https://charts.invalid", user, password).await.unwrap_err().contains("user name and a password"));
    }
}
