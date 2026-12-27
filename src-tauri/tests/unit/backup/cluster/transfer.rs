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
