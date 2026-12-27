use super::*;

fn run(id: &str, state: CiState, stopped: bool) -> Run {
    Run {
        id: id.into(),
        name: "Tests".into(),
        number: id.into(),
        title: "Fix it".into(),
        commit: "abc".into(),
        branch: "main".into(),
        state,
        detail: String::new(),
        stopped,
        started_at: None,
        finished_at: None,
        url: String::new(),
        workflow: String::new(),
        can_rerun: false,
        can_cancel: false,
    }
}

#[tokio::test]
async fn a_failure_is_told_once_and_old_ones_never() {
    let pool = crate::live_tests::pool().await;
    let source = Source { repo_url: String::new(), branch: "main".into(), projects: vec!["shop".into(), "shop-staging".into()] };
    let at = |runs: Vec<Run>| {
        let (pool, source) = (&pool, &source);
        async move { look(pool, "x", source, &runs).await.unwrap() }
    };
    let old = || run("1", CiState::Failed, false);
    assert_eq!(at(vec![old()]).await, None, "the first look");
    assert_eq!(at(vec![run("2", CiState::Running, false), old()]).await, None);
    let failed = || run("2", CiState::Failed, false);
    let told = at(vec![failed(), old()]).await;
    assert_eq!(told, Some(("shop, shop-staging: CI failed".into(), "Tests #2 on main: Fix it".into())));
    assert_eq!(at(vec![failed(), old()]).await, None, "also after a restart: it is in the database");
    assert_eq!(at(vec![run("3", CiState::Failed, true), failed(), old()]).await, None, "somebody cancelled it");
    // Repeated, and it failed again.
    assert_eq!(at(vec![run("2", CiState::Running, false), old()]).await, None);
    assert!(at(vec![failed(), old()]).await.is_some());
    // The app was closed for a while: one message, not three.
    let many = ["6", "5", "4"].map(|id| run(id, CiState::Failed, false)).to_vec();
    assert!(at(many).await.unwrap().1.starts_with("3 runs failed. The newest: Tests #6"));

    forget_others(&pool, &BTreeMap::new()).await;
    assert_eq!(at(vec![failed()]).await, None, "watched again after a pause");
}

#[tokio::test]
async fn environments_of_one_branch_are_one_source() {
    let pool = crate::live_tests::pool().await;
    sqlx::query("INSERT INTO servers (id, name, host, username, created_at) VALUES ('s', 's', 'h', 'u', '')").execute(&pool).await.unwrap();
    for (id, url, branch) in [
        ("a", "git@github.com:me/shop.git", "main"),
        ("b", "https://github.com/me/shop", "main"),
        ("c", "https://github.com/me/shop", "staging"),
    ] {
        sqlx::query("INSERT INTO projects (id, server_id, name, repo_url, branch, deploy_path, created_at) VALUES (?, 's', ?, ?, ?, '/srv', '')")
            .bind(id)
            .bind(id)
            .bind(url)
            .bind(branch)
            .execute(&pool)
            .await
            .unwrap();
    }
    let projects: Vec<Project> = sqlx::query_as("SELECT * FROM projects ORDER BY id").fetch_all(&pool).await.unwrap();
    let sources = sources(&projects);
    assert_eq!(sources.len(), 2);
    assert_eq!(sources["github.com/me/shop#main"].projects, ["a", "b"]);
}
