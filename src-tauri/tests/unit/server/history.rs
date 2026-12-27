use super::*;

#[test]
fn the_forecast_follows_the_growth_since_the_last_clean_up() {
    let grow = |from: f64, per_day: f64, hours: std::ops::Range<i64>| {
        hours.clone().map(move |h| ((h * HOUR) as f64, from + per_day * (h - hours.start) as f64 / 24.0)).collect::<Vec<_>>()
    };
    let days = days_until_full(&grow(50.0, 2.0, 0..49)).unwrap();
    assert!((days - 23.0).abs() < 0.01, "{days}");
    let cleaned = [grow(80.0, 5.0, 0..48), grow(40.0, 1.0, 48..97)].concat();
    assert!((days_until_full(&cleaned).unwrap() - 58.0).abs() < 0.01);
    assert_eq!(days_until_full(&grow(50.0, 5.0, 0..12)), None);
    assert_eq!(days_until_full(&grow(50.0, 0.0, 0..100)), None);
    assert_eq!(days_until_full(&grow(50.0, 0.01, 0..100)), None);
    assert_eq!(days_until_full(&[]), None);
}

#[tokio::test]
async fn history_is_averaged_and_old_values_go() {
    let pool = crate::live_tests::pool().await;
    sqlx::query("INSERT INTO servers (id, name, host, username, created_at) VALUES ('s', 's', 'h', 'u', '')").execute(&pool).await.unwrap();
    let now = Utc::now().timestamp() / 3600 * 3600;
    for (at, cpu, disk) in [(now - 60, Some(10.0), 50.0), (now - 120, None, 50.0), (now - 7200, Some(90.0), 40.0), (now - KEEP_SECONDS - 7200, Some(1.0), 1.0)] {
        sqlx::query("INSERT INTO server_metrics (server_id, at, cpu, disk) VALUES ('s', ?, ?, ?)").bind(at).bind(cpu).bind(disk).execute(&pool).await.unwrap();
    }
    let hour = read(&pool, "s", 60, now).await.unwrap();
    let names: Vec<_> = hour.iter().map(|s| s.labels["name"].as_str()).collect();
    // Nothing was measured of the memory.
    assert_eq!(names, vec!["CPU", "Disk"]);
    assert_eq!(hour[0].points, vec![((now - 60) as f64, 10.0)]);
    assert_eq!(hour[1].points.len(), 2);
    // 30 days: stretches of 2.4 hours.
    assert!(read(&pool, "s", 43200, now).await.unwrap()[1].points.len() <= 2);

    forget_old(&pool).await;
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM server_metrics").fetch_one(&pool).await.unwrap();
    assert_eq!(left, 3);
    record(&pool, "s", &NodeUsage { mem_bytes: Some(1), mem_capacity: Some(4), ..Default::default() }).await;
    assert_eq!(read(&pool, "s", 60, now).await.unwrap().iter().find(|s| s.labels["name"] == "Memory").unwrap().points[0].1, 25.0);
}
