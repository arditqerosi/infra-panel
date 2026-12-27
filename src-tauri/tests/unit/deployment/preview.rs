use super::*;

#[test]
fn reads_commits_files_and_what_would_be_lost() {
    let preview = read(&format!(
        "aa\tSam\t2026-01-01T00:00:00Z\tFix\tit\n{SEPARATOR}\nM\tapp.py\nR100\told name\tnew name\n{SEPARATOR}\n{SEPARATOR}\n M compose.yml\n"
    ));
    assert_eq!(preview.commits[0].subject, "Fix\tit");
    assert_eq!(preview.files[1], ChangedFile { change: "R".into(), path: "old name → new name".into() });
    assert!(preview.dropped.is_empty());
    assert_eq!(preview.overwritten, vec!["compose.yml"]);
    assert_eq!(read(&format!("{SEPARATOR}\n{SEPARATOR}\n{SEPARATOR}\n")), Preview::default());
}
