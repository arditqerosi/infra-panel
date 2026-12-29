use super::*;

fn at(day: i64) -> DateTime<Utc> {
    date("2026-01-01T00:00:00Z").unwrap() + Duration::days(day)
}

fn item(expires: DateTime<Utc>) -> ExpiryItem {
    ExpiryItem {
        key: "site:example.com".into(),
        kind: "site".into(),
        name: "example.com".into(),
        place: "HTTPS".into(),
        expires: Some(expires.to_rfc3339()),
        warn_from: Some(warn_from(None, expires).to_rfc3339()),
        error: None,
        site_id: None,
    }
}

#[test]
fn a_short_lived_certificate_is_not_always_about_to_expire() {
    assert_eq!(warn_from(Some(at(0)), at(90)), at(76));
    assert_eq!(warn_from(Some(at(0)), at(6)), at(4));
    assert_eq!(warn_from(None, at(365)), at(351));
}

#[tokio::test]
async fn each_step_is_told_once_until_the_date_changes() {
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    migrate(&pool).await.unwrap();
    let old = [item(at(100))];
    let mut told = Vec::new();
    for day in [50, 87, 88, 98, 99, 101, 102] {
        told.extend(news(&pool, &old, at(day)).await.into_iter().map(|(_, text)| (day, text)));
    }
    assert_eq!(
        told,
        vec![
            (87, "example.com (HTTPS) in 13 days".to_string()),
            (98, "example.com (HTTPS) in 2 days".to_string()),
            (101, "example.com (HTTPS) on 11 Apr 2026".to_string()),
        ]
    );
    let renewed = [item(at(190))];
    assert!(news(&pool, &renewed, at(102)).await.is_empty());
    assert_eq!(news(&pool, &renewed, at(180)).await.len(), 1);
}

#[tokio::test]
async fn vpn_gateways_and_devices_run_out_too() {
    use crate::vpn::model::tests::{device, gateway};
    use crate::vpn::model::{Device, Gateway};
    let pool = crate::live_tests::pool().await;
    sqlx::query("INSERT INTO servers (id, name, host, port, username, created_at) VALUES ('s1', 'web-01', 'b', 22, 'u', 'x')").execute(&pool).await.unwrap();
    let ends = "2027-12-29T00:00:00+00:00".to_string();
    gateways::insert(&pool, &Gateway { server_cert_expires_at: Some(ends.clone()), ..gateway() }).await.unwrap();
    gateways::insert_device(&pool, &Device { expires_at: ends.clone(), ..device() }).await.unwrap();
    gateways::insert_device(&pool, &Device { id: "d2".into(), address: "10.8.0.99".into(), expires_at: ends, removing: true, ..device() }).await.unwrap();
    let kinds: Vec<String> = vpn(&pool).await.into_iter().map(|item| format!("{} {}", item.kind, item.place)).collect();
    assert_eq!(kinds, ["vpn_gateway web-01", "vpn_device web-01"]);
}
