use super::*;

#[tokio::test]
async fn copies_are_on_from_the_start_and_the_first_is_due_at_once() {
    let pool = crate::live_tests::pool().await;
    let cluster = crate::live_tests::cluster();
    crate::cluster::repository::save(&pool, &cluster).await.unwrap();
    assert_eq!(settings(&pool, &cluster.id).await.unwrap(), Settings::default());
    assert!(state(&pool, &cluster.id).await.unwrap().is_none());
    start(&pool, &cluster.id).await.unwrap();
    assert!(schedule::due(&state(&pool, &cluster.id).await.unwrap().unwrap(), "daily", 3).is_some());

    let off = Settings { schedule: None, ..Settings::default() };
    save(&pool, &cluster.id, &off).await.unwrap();
    assert_eq!(settings(&pool, &cluster.id).await.unwrap(), off, "off stays off");
    save(&pool, &cluster.id, &Settings::default()).await.unwrap();
    assert!(schedule::due(&state(&pool, &cluster.id).await.unwrap().unwrap(), "daily", 3).is_none(), "no time before it was set is made up for");
}
