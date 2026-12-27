use super::*;
use crate::ci::testing::{serve, Reply};

#[test]
fn control_sequences_are_removed() {
    for (raw, shown) in [
        ("\u{1b}[31mred\u{1b}[0m\n\u{1b}[2J\u{1b}[Hnext", "red\nnext"),
        ("\u{1b}]0;title\u{7}a \u{1b}]52;c;ZXZpbA==\u{1b}\\b", "a b"),
        ("\u{1b}]8;;https://example.com\u{1b}\\link\u{1b}]8;;\u{1b}\\", "link"),
        // An unfinished sequence takes its own line at most.
        ("\u{1b}]0;never ends\nstill here", "\nstill here"),
        ("\u{9b}31mred \u{1b}(Bplain \u{0}\u{8}bell\u{7}", "red plain bell"),
        ("section_start:1560896352:test\r\u{1b}[0KRun the tests", "Run the tests"),
        ("10%\r50%\r100%\r\ndone", "100%\ndone"),
        ("safe\u{202e}txt.exe", "safetxt.exe"),
        ("a\tb – ü 日本", "a\tb – ü 日本"),
    ] {
        assert_eq!(clean(raw), shown, "{raw:?}");
    }
}

#[test]
fn a_name_is_one_short_line() {
    assert_eq!(label(" fix\u{1b}[1m it \nmore"), "fix it");
    assert_eq!(label(&"x".repeat(5000)).len(), LABEL);
}

#[tokio::test]
async fn only_the_end_of_a_long_log_is_kept() {
    let body = (0..1000).map(|n| format!("line {n}\n")).collect::<String>();
    let host = serve(vec![("GET /log", Reply::ok(&body))]).await;
    let get = || reqwest::get(format!("{}/log", host.address));
    let log = read_up_to(get().await.unwrap(), 100, 1_000_000).await.unwrap();
    assert!(log.cut && log.text.len() <= 100, "{log:?}");
    assert!(log.text.starts_with("line 9") && log.text.ends_with("line 999\n"), "{log:?}");
    let log = read_up_to(get().await.unwrap(), 1_000_000, 1_000_000).await.unwrap();
    assert_eq!((log.cut, log.text), (false, body.clone()));
    assert!(read_up_to(get().await.unwrap(), 100, 5000).await.unwrap_err().text.contains("too big"));
}
