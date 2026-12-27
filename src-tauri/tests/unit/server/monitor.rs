use super::*;

pub fn look_command() -> String {
    command()
}

pub fn read_problems(output: &str) -> (ServerHealth, BTreeMap<String, String>) {
    read("test", output, |host| usage_problems(host, &Limits::default(), &BTreeMap::new(), &mut BTreeMap::new()))
}

fn output(disk_used: u32, containers: &str) -> String {
    format!("4\n0.5 0 0 1/1 1\n8000\n6000\n/dev/sda1 100 {disk_used} 60 40% /\ncpu 1 0 1 8\ncpu 2 0 2 9\n{CONTAINERS}\n{containers}")
}

fn server() -> Server {
    Server {
        id: "s".into(),
        name: "web".into(),
        host: "h".into(),
        port: 22,
        username: "u".into(),
        auth_type: "key".into(),
        ssh_key_encrypted: None,
        password_encrypted: None,
        monitored: true,
        jump_server_id: None,
        created_at: String::new(),
    }
}

#[test]
fn only_containers_in_trouble_are_problems() {
    let (health, problems) = read_problems(&output(
        40,
        "ok\n/web\talways\trunning\t0\thealthy\n/job\tno\texited\t0\t\n/stopped\tno\texited\t143\t\n\
             /crashed\tno\texited\t1\t\n/db\tunless-stopped\texited\t0\t\n/loop\talways\trestarting\t1\t\n/api\tno\trunning\t0\tunhealthy\n",
    ));
    assert_eq!(health.containers, Some(7));
    assert_eq!(
        problems.values().cloned().collect::<Vec<_>>(),
        vec!["api is unhealthy", "crashed stopped (exit code 1)", "db stopped (exit code 0)", "loop keeps restarting"]
    );
}

#[test]
fn a_server_without_docker_is_fine() {
    let (health, problems) = read_problems(&output(40, ""));
    assert_eq!(health.containers, None);
    assert!(problems.is_empty());
    assert_eq!(read_problems(&output(40, "ok\n")).0.containers, Some(0));
}

#[test]
fn a_full_disk_is_told_once_while_it_moves_around_the_limit() {
    let mut memory = Memory::default();
    let mut told = Vec::new();
    for used in [50, 91, 92, 89, 91, 88, 90] {
        told.extend(after_look(&mut memory, &server(), &Limits::default(), &Ok(output(used, ""))).1);
    }
    assert_eq!(told, vec!["Disk is 92% full"]);
    assert!(after_look(&mut memory, &server(), &Limits::default(), &Ok(output(80, ""))).0.problems.is_empty());
}

#[tokio::test]
async fn a_restart_that_was_asked_for_is_told_once() {
    let monitor = ServerMonitor::default();
    let ids = ["jump".to_string(), "behind".to_string()];
    monitor.expect_away(&ids, Duration::from_secs(60)).await;
    assert!(monitor.is_away("jump").await && monitor.is_away("behind").await && !monitor.is_away("other").await);
    monitor.away_is_over("jump", &ids, true).await;
    assert!(!monitor.is_away("jump").await && !monitor.is_away("behind").await);
    // Gone again after it came back: that is news. Containers that stayed down are not.
    assert!(!monitor.is_told("jump", false).await && monitor.is_told("jump", true).await && !monitor.is_told("jump", true).await);
    assert!(!monitor.is_told("behind", true).await);

    monitor.away_is_over("jump", &ids, false).await;
    assert!(monitor.is_told("jump", false).await && !monitor.is_told("jump", false).await);

    // An app that lost sight of the restart looks again by itself.
    monitor.expect_away(&ids, Duration::ZERO).await;
    assert!(!monitor.is_away("jump").await);
}

#[test]
fn own_limits_count_and_a_short_peak_does_not() {
    let host = |cpu, disk| NodeUsage {
        cpu_m: Some(cpu),
        cpu_capacity_m: Some(100),
        disk_used: Some(disk),
        disk_capacity: Some(100),
        ..Default::default()
    };
    let limits = Limits { cpu: Some(80.0), memory: Some(10.0), disk: None };
    let (mut before, mut busy) = (BTreeMap::new(), BTreeMap::new());
    let mut told = Vec::new();
    for cpu in [90, 90, 20, 90, 90, 90, 90, 90, 78, 70] {
        before = usage_problems(&host(cpu, 99), &limits, &before, &mut busy);
        told.push(before.len());
    }
    assert_eq!(told, vec![0, 0, 0, 0, 0, 0, 0, 1, 1, 0]);
}

#[test]
fn an_outage_does_not_tell_older_problems_again() {
    let mut memory = Memory::default();
    let down = || Err(Failure::Network("timed out".into()));
    let mut told = Vec::new();
    for seen in [Ok(output(95, "")), down(), down(), down(), Ok(output(95, "")), Ok(output(95, ""))] {
        told.extend(after_look(&mut memory, &server(), &Limits::default(), &seen).1);
    }
    // The disk was already full at the first look, and stays known through the outage.
    assert_eq!(told, vec!["The server does not answer"]);
}
