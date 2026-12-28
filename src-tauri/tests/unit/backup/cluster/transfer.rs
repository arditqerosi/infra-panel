use super::*;

#[tokio::test]
async fn only_a_complete_file_becomes_a_backup() {
    let path = std::env::temp_dir().join(format!("end-{}", uuid::Uuid::new_v4()));
    for (text, good) in [(&b"data"[..], false), (END, false), (b"da", false)] {
        tokio::fs::write(&path, text).await.unwrap();
        assert_eq!(take_off_the_end(&path).await.is_ok(), good);
    }
    tokio::fs::write(&path, [b"data", END].concat()).await.unwrap();
    take_off_the_end(&path).await.unwrap();
    assert_eq!(tokio::fs::read(&path).await.unwrap(), b"data");
    tokio::fs::remove_file(&path).await.unwrap();
}


#[test]
fn a_volume_counts_as_backed_up_only_by_a_backup_of_its_own_pod() {
    let results = vec![
        (vec!["data/db-0".to_string()], Ok("shop (data.db)".to_string())),
        (vec!["data/two".to_string()], Ok("a (data.two)".to_string())),
        (vec!["data/two".to_string()], Err("b failed".to_string())),
    ];
    assert_eq!(volume_backup("data/db-0", &results), VolumeBackup { claim: "data/db-0".into(), databases: vec!["shop (data.db)".into()], problem: None });
    assert_eq!(volume_backup("data/two", &results).problem.as_deref(), Some("b failed"));
    let other_copy = volume_backup("data/db-1", &results);
    assert!(other_copy.databases.is_empty() && other_copy.problem.is_some());
}
