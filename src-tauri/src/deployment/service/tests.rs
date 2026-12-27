use super::*;

#[test]
fn a_checked_commit_is_deployed_and_not_the_branch() {
    let checked = Checked { commit: "a".repeat(40), note: String::new() };
    assert_eq!(exact_commit(&DeployKind::Manual, Some(&checked)), Some(checked.commit.as_str()));
    assert_eq!(exact_commit(&DeployKind::Auto("b".repeat(40)), Some(&checked)), Some(checked.commit.as_str()));
    assert_eq!(exact_commit(&DeployKind::Rollback("old".into()), None), Some("old"));
    assert_eq!(exact_commit(&DeployKind::Planned, None), None);
}
