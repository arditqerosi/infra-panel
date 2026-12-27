use super::*;

const CRONTAB: &str = "# backups, ask Ann first\nPATH=/usr/bin:/bin a b c d e\nMAILTO=\"\"\n\n0 3 * * *   /srv/backup.sh  --all\n@daily /srv/clean.sh one two three four five\n#DISABLED# */5 * * * * /srv/ping.sh\n# 0 4 * * * old\n";

#[test]
fn finds_the_jobs_between_the_other_lines() {
    let jobs = parse_crontab(CRONTAB);
    let found: Vec<_> = jobs.iter().map(|j| (j.id, j.schedule.as_str(), j.command.as_str(), j.enabled)).collect();
    assert_eq!(
        found,
        vec![
            (4, "0 3 * * *", "/srv/backup.sh  --all", true),
            (5, "@daily", "/srv/clean.sh one two three four five", true),
            (6, "*/5 * * * *", "/srv/ping.sh", false),
        ]
    );
}

#[test]
fn a_change_leaves_every_other_line_as_it_was() {
    let removed = replace_line(CRONTAB, 4, |_| None).unwrap();
    assert_eq!(removed, CRONTAB.replace("0 3 * * *   /srv/backup.sh  --all\n", ""));
    let changed = replace_line(CRONTAB, 6, |_| Some("1 1 1 1 1 x".into())).unwrap();
    assert_eq!(changed, CRONTAB.replace("#DISABLED# */5 * * * * /srv/ping.sh", "1 1 1 1 1 x"));
    // A comment or a variable is not a job.
    assert!(replace_line(CRONTAB, 0, |_| None).is_err());
    assert!(replace_line(CRONTAB, 1, |_| None).is_err());
    assert!(replace_line(CRONTAB, 99, |_| None).is_err());
}

#[test]
fn a_failed_read_is_not_an_empty_crontab() {
    assert_eq!(parse_answer("a\n---crontab-end:0\n", "").unwrap(), "a\n");
    assert_eq!(parse_answer("---crontab-end:1\n", "no crontab for root\n").unwrap(), "");
    assert!(parse_answer("---crontab-end:1\n", "You are not allowed to use this program").is_err());
    assert!(parse_answer("---crontab-end:127\n", "sh: crontab: not found").is_err());
    assert!(parse_answer("0 3 * * * half of the fi", "").is_err());
}

#[test]
fn a_new_job_is_checked() {
    assert_eq!(job_line(" 0 3 * * * ", "x y").unwrap(), "0 3 * * * x y");
    assert_eq!(job_line("@reboot", "x").unwrap(), "@reboot x");
    for (schedule, command) in [("0 3 * *", "x y"), ("0 3 * * * *", "x"), ("PATH=x", "y"), ("0 3 * * *", ""), ("0 3 * * *", "x\n* * * * * y")] {
        assert!(job_line(schedule, command).is_err(), "{schedule} {command}");
    }
}
