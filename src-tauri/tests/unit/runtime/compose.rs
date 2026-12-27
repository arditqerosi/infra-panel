use super::*;
use crate::project::model::Project;

const PS: &str = "aaa111\tshop-web-1\tnginx:1.27\trunning\tUp 2 hours\tshop\tweb\t/srv/shop\t/srv/shop/compose.yml\n\
bbb222\tshop-web-2\tnginx:1.27\texited\tExited (1) 3 minutes ago\tshop\tweb\t/srv/shop\t/srv/shop/compose.yml\n\
ccc333\tshop-db-1\tpostgres:17\trunning\tUp 2 hours (healthy)\tshop\tdb\t/srv/shop\t/srv/shop/compose.yml\n\
ddd444\twatchtower\tcontainrrr/watchtower\trunning\tUp 5 days\t\t\t\t\n";

#[test]
fn groups_containers_into_services() {
    let workloads = workloads_from(&parse_ps(PS));
    assert_eq!(workloads.len(), 3);

    let web = workloads.iter().find(|w| w.id == "ComposeService/shop/web").unwrap();
    assert_eq!((web.desired, web.ready), (2, 1));
    assert_eq!(web.status, "degraded");
    assert!(web.scalable);

    let db = workloads.iter().find(|w| w.name == "db").unwrap();
    assert_eq!(db.status, "healthy");

    let lone = workloads.iter().find(|w| w.kind == "Container").unwrap();
    assert_eq!(lone.id, "Container//watchtower");
    assert!(!lone.scalable);
}

#[test]
fn reads_docker_stats() {
    let containers = parse_ps(PS);
    let usage = parse_stats(
        "shop-web-1\t12.50%\t123.4MiB / 1.9GiB\nwatchtower\t0.00%\t8MiB / 7.6GiB\n",
        &containers,
    );
    assert_eq!(usage[0].cpu_m, 125);
    assert_eq!(usage[0].mem_bytes, 129394278);
    assert_eq!(usage[0].mem_limit, Some(2040109466));
    assert_eq!(usage[0].workload_id.as_deref(), Some("ComposeService/shop/web"));
    assert_eq!(usage[1].workload_id.as_deref(), Some("Container//watchtower"));
}

#[test]
fn reads_the_host() {
    let host = parse_host(
        "web-1",
        "4\n0.52 0.40 0.35 1/312 9911\n8000000\n6000000\n/dev/sda1 100000 40000 60000 40% /\ncpu 100 0 100 800 0 0 0 0\ncpu 150 0 150 900 0 0 0 0\n",
    );
    assert_eq!(host.cpu_capacity_m, Some(4000));
    // 100 busy jiffies out of 200 between the two samples: half of 4 cores.
    assert_eq!(host.cpu_m, Some(2000));
    assert_eq!(host.mem_bytes, Some(2000000 * 1024));
    assert_eq!(host.mem_capacity, Some(8000000 * 1024));
    assert_eq!(host.disk_used, Some(40000 * 1024));
    assert_eq!(host.load, Some(0.52));
}

#[test]
fn the_old_containers_run_until_the_new_images_are_built() {
    let project = Project {
        id: "p".into(),
        server_id: "s".into(),
        name: "shop".into(),
        repo_url: Some("git@example.com:shop.git".into()),
        branch: "main".into(),
        deploy_path: "/srv/shop".into(),
        compose_file: "compose.yml".into(),
        pre_deploy: Some("make backup".into()),
        post_deploy: Some("make smoke".into()),
        auto_deploy: false,
        discovered: false,
        environment: None,
        backup_before_deploy: false,
        backup_schedule: None,
        backup_hour: 3,
        backup_copy_to: None,
        deployed_by: "app".into(),
        only_when_ci_passed: false,
        created_at: String::new(),
    };
    assert_eq!(
        deploy_script(&project, None, false),
        "cd /srv/shop && make backup && git fetch origin && \\\ngit reset --hard origin/main && docker compose -f compose.yml pull && \\\ndocker compose -f compose.yml build && \\\necho 'Built. Replacing the containers...' && \\\ndocker compose -f compose.yml up -d --force-recreate"
    );

    assert_eq!(
        rebuild_script(&project, None, false),
        deploy_script(&project, None, false).replace("compose.yml build &&", "compose.yml build --pull --no-cache &&")
    );

    let commit = "a".repeat(40);
    let rollback = deploy_script(&project, Some(&commit), true);
    assert!(rollback.contains(&format!("git reset --hard {commit} && ")));
    assert!(rollback.contains("--env-file .env.panel -f compose.yml up -d --force-recreate"));
    assert_eq!(rollback.matches("[ -f .env ] && echo").count(), 3);
}
