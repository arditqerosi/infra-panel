use super::*;

const LOG: &str = "2026-12-20T10:00:00+0100 web sshd[10]: Accepted publickey for deploy from 198.51.100.4 port 5000 ssh2: ED25519 SHA256:x
2026-12-21T10:00:00+0100 web sshd-session[11]: Accepted publickey for deploy from 198.51.100.4 port 5001 ssh2
Dec 21 10:00:01 web sshd[12]: Invalid user admin from 203.0.113.9 port 4000
Dec 21 10:00:02 web sshd[12]: Failed password for invalid user admin from 203.0.113.9 port 4000 ssh2
Dec 21 10:00:02 web sshd[12]: Connection closed by invalid user admin 203.0.113.9 port 4000 [preauth]
Dec 21 10:00:09 web sshd[13]: Connection closed by authenticating user root 203.0.113.9 port 4001 [preauth]
Dec 21 10:00:09 web sshd[14]: Invalid user x from 198.51.100.4 from 203.0.113.9 port 4002
Dec 21 10:00:09 web sshd[15]: Invalid user  from 203.0.113.7 port 4002
";

fn day(text: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(&format!("{text} 12:00:00"), "%Y-%m-%d %H:%M:%S").unwrap()
}

#[test]
fn what_is_older_than_a_week_is_left_out() {
    assert_eq!(read(LOG, day("2026-12-27")).accepted[0].count, 1);
    assert_eq!(read(LOG, day("2027-01-02")), SignIns::default());
    // Without a year, December is the last one also in January.
    assert_eq!(time("Dec 31 10:00:00", day("2027-01-02")), Some(day("2026-12-31") - Duration::hours(2)));
    assert_eq!(time("2026-12-26T17:02:59.994219+00:00", day("2026-12-26")).unwrap().year(), 2026);
}

#[test]
fn counts_tries_and_not_lines() {
    let found = read(LOG, day("2026-12-22"));
    assert_eq!(found.accepted.len(), 1);
    assert_eq!((found.accepted[0].count, found.accepted[0].last.as_str()), (2, "2026-12-21T10:00:00+0100"));
    assert_eq!(found.refused[0].address, "203.0.113.9");
    assert_eq!(found.refused[0].count, 3);
    assert_eq!(found.refused[0].last, "Dec 21 10:00:09");
    // The address inside a made-up user name is not blamed.
    assert_eq!(found.refused.len(), 2);
}

#[test]
fn says_where_an_address_is_from() {
    let found = read(&LOG.replace("198.51.100.4", "193.0.6.139").replace("203.0.113.9", "8.8.8.8"), day("2026-12-22"));
    assert_eq!(found.accepted[0].country.as_deref(), Some("NL"));
    assert_eq!(found.refused[0].country.as_deref(), Some("US"));
}

#[tokio::test]
async fn only_a_later_address_is_new() {
    let pool = crate::live_tests::pool().await;
    sqlx::query("INSERT INTO servers (id, name, host, username, created_at) VALUES ('s', 's', 'h', 'u', '')").execute(&pool).await.unwrap();
    let mut look = read(LOG, day("2026-12-22")).accepted;
    mark_new(&pool, "s", &mut look).await.unwrap();
    assert!(!look[0].new);
    look.push(SignIn { address: "192.0.2.1".into(), ..look[0].clone() });
    for _ in 0..2 {
        mark_new(&pool, "s", &mut look).await.unwrap();
        assert_eq!((look[0].new, look[1].new), (false, true));
    }
}
