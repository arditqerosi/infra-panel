use super::*;
use crate::server::upkeep::RunningContainer;

fn quick() -> Machine {
    Machine { look_every: Duration::from_millis(1), give_up: Duration::from_millis(60), ..Machine::default() }
}

async fn after(answers: Vec<Answer>, last: fn() -> Answer) -> Result<(), String> {
    let mut answers = answers.into_iter();
    wait_back("old", &quick(), || {
        let answer = answers.next().unwrap_or_else(last);
        async move { answer }
    })
    .await
}

#[tokio::test]
async fn only_another_boot_id_proves_a_restart() {
    let id = |id: &str| Answer::BootId(id.to_string());
    assert_eq!(after(vec![id("old"), Answer::Nothing, Answer::Refused("booting".into()), id("new")], || Answer::Nothing).await, Ok(()));
    assert!(after(vec![], || Answer::BootId("old".into())).await.unwrap_err().contains("did not restart"));
    assert!(after(vec![id("old")], || Answer::Nothing).await.unwrap_err().contains("has not come back"));
    let locked_out = after(vec![Answer::Nothing], || Answer::Refused("Authentication failed".into())).await.unwrap_err();
    assert!(locked_out.contains("does not let the app sign in: Authentication failed"), "{locked_out}");
}

#[test]
fn says_what_does_not_run_and_why() {
    let container = |name: &str, policy: &str, comes_back| RunningContainer { name: name.into(), policy: policy.into(), comes_back };
    let docker = |running| Docker { at_boot: AtBoot::Yes, running, starts: vec![] };
    let before = docker(vec![container("db", "always", true), container("tool", "no", false), container("web", "always", true)]);
    let found = compare(&before, Some(&docker(vec![container("web", "always", true)])));
    assert_eq!(found.back, ["web"]);
    assert!(found.missing[0].why.contains("logs") && found.missing[1].why.contains("policy is no"));
    assert_eq!(summary(&found), "The server restarted. These containers do not run: db, tool.");
    assert_eq!(compare(&before, None).missing.len(), 3);
}

#[tokio::test]
async fn everything_behind_a_jump_server_goes_with_it() {
    let pool = crate::live_tests::pool().await;
    for (id, jump) in [("a", None), ("b", Some("a")), ("c", Some("b")), ("d", None)] {
        sqlx::query("INSERT INTO servers (id, name, host, username, jump_server_id, created_at) VALUES (?1, ?1, 'h', 'u', ?2, '')")
            .bind(id)
            .bind(jump)
            .execute(&pool)
            .await
            .unwrap();
    }
    let names = |servers: Vec<Server>| servers.into_iter().map(|s| s.name).collect::<Vec<_>>();
    assert_eq!(names(all_behind(&pool, "a").await.unwrap()), ["b", "c"]);
    assert!(names(all_behind(&pool, "c").await.unwrap()).is_empty());
}
