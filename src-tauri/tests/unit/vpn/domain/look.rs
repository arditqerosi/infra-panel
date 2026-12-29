use super::*;

const COMPOSE: &str = "folder=/srv/blog\nfolder=/data/blog\ndocker=[name=seccomp,profile=default name=cgroupns]\ncontainer=blog-nginx-1|nginx:alpine|/srv/blog|0.0.0.0:80->80/tcp, :::80->80/tcp, 0.0.0.0:443->443/tcp\ncontainer=blog-web-1|blog|/data/blog|0.0.0.0:3000->3000/tcp\ncontainer=blog-db-1|postgres:17|/srv/blog|127.0.0.1:5432->5432/tcp\ncontainer=other-1|x|/srv/other|0.0.0.0:9000->9000/tcp\nnat=yes\nlistens=0.0.0.0:443 docker-proxy\nlistens=0.0.0.0:3000 docker-proxy\nlistens=0.0.0.0:22 sshd\nlistens=127.0.0.53%lo:53 systemd-resolve\naddress=2001:db8::24\naddress=fd07::1\naddress=172.17.0.1\naddress=203.0.113.24\ncertbot=staging.example.com webroot\nend\n";

fn judged(text: &str, of_project: bool) -> DomainLook {
    judge(&read_facts(text), "staging.example.com", of_project, 22)
}

fn level(look: &DomainLook, title: &str) -> Option<Level> {
    look.findings.iter().find(|f| f.title == title).map(|f| f.level)
}

#[test]
fn a_port_of_the_project_stops_it_and_others_do_not() {
    let look = judged(COMPOSE, true);
    assert_eq!((look.proxy, look.ports.clone(), look.unsure.clone(), look.ready), (Some(Proxy::Nginx), vec![3000], vec![], false));
    assert_eq!(look.addresses, ["2001:db8::24", "203.0.113.24"]);
    assert_eq!(level(&look, "The certificate renews over HTTP"), Some(Level::Warning));
    let fixed = COMPOSE.replace("0.0.0.0:3000", "127.0.0.1:3000");
    assert!(judged(&fixed, true).ready);
}

#[test]
fn a_port_that_nobody_can_explain_is_named() {
    // No project, or one of which no container runs.
    for (text, of_project) in [(COMPOSE.to_string(), false), (COMPOSE.replace("folder=", "folder=/elsewhere"), true)] {
        let look = judged(&text, of_project);
        assert_eq!((look.ready, look.ports.len(), look.unsure.clone()), (true, 0, vec![3000, 9000]));
        assert_eq!(level(&look, "Other open ports"), Some(Level::Warning));
    }
    // An application outside Docker, or in the network of the host.
    let host = COMPOSE.replace("listens=0.0.0.0:22 sshd", "listens=*:8000 node\nlistens=[::]:2222 sshd\nlistens=[::]:22 ?\nlistens=10.8.0.1:7000 x");
    assert_eq!(judged(&host, true).unsure, [8000]);
}

#[test]
fn docker_that_hides_the_visitor() {
    let rootless = COMPOSE.replace("name=cgroupns", "name=rootless");
    assert_eq!(level(&judged(&rootless, false), "Docker runs without root"), Some(Level::Bad));
    let emptied = COMPOSE.replace("nat=yes", "nat=no");
    assert_eq!(level(&judged(&emptied, false), "Docker lost its firewall rules"), Some(Level::Bad));
    assert_eq!(level(&judged(COMPOSE, false), "Docker"), Some(Level::Fine));
    // Not seen is not fine.
    assert_eq!(level(&judged(&COMPOSE.replace("nat=yes\n", ""), false), "Docker"), Some(Level::Warning));
    let hidden = judged("docker_hidden=yes\nlistens=0.0.0.0:3000 ?\nend\n", true);
    assert_eq!((level(&hidden, "Docker"), hidden.unsure), (Some(Level::Warning), vec![3000]));
}

#[test]
fn a_proxy_on_the_server_itself() {
    assert_eq!(judged("listens=0.0.0.0:443 caddy\nend\n", false).proxy, Some(Proxy::Caddy));
    let other = judged("listens=*:443 haproxy\nend\n", false);
    assert!(other.proxy.is_none() && other.ready && level(&other, "Proxy") == Some(Level::Warning));
    let hidden = judged("listens=*:443 ?\nend\n", false);
    assert!(hidden.findings[0].detail.contains("may not see"));
    assert!(judged("end\n", false).findings[0].detail.contains("Nothing was found"));
}

#[test]
fn published_ports() {
    assert_eq!(public_ports("0.0.0.0:8000-8002->8000-8002/tcp, [::]:80->80/tcp, :::81->81/tcp, 9000/tcp, 0.0.0.0:53->53/udp"), [80, 81, 8000, 8001, 8002]);
    assert!(public_ports("127.0.0.1:1->1/tcp, 10.8.0.1:2->2/tcp, [::1]:3->3/tcp").is_empty());
}

#[cfg(unix)]
#[test]
fn the_script_is_valid_and_its_answer_must_be_whole() {
    for folder in [None, Some("~/my app"), Some("/srv/it's")] {
        let output = std::process::Command::new("sh").args(["-n", "-c", &script(folder)]).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    }
    assert_eq!(quote_folder("~/app"), "\"$HOME\"/'app'");
    assert!(!read_facts("docker=x\n").ended && read_facts(COMPOSE).ended);
}
