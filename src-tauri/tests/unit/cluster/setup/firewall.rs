use super::*;

const OTHER: [Ipv4Addr; 1] = [Ipv4Addr::new(10, 0, 0, 2)];

const COMPLETE: &str = "Status: active

To                         Action      From
--                         ------      ----
22/tcp                     ALLOW       Anywhere
Anywhere                   ALLOW       10.0.0.2
Anywhere                   ALLOW       10.42.0.0/16               # pods
Anywhere                   ALLOW       10.43.0.0/16

Anywhere                   ALLOW FWD   10.42.0.0/16
10.42.0.0/16               ALLOW FWD   Anywhere";

#[test]
fn ufw_with_only_ssh_needs_every_line() {
    let missing = Firewall::Ufw("Status: active\n22/tcp    ALLOW    Anywhere".into()).missing(&OTHER);
    assert_eq!(
        missing,
        [
            "sudo ufw allow from 10.0.0.2",
            "sudo ufw allow from 10.42.0.0/16",
            "sudo ufw allow from 10.43.0.0/16",
            "sudo ufw route allow from 10.42.0.0/16",
            "sudo ufw route allow to 10.42.0.0/16",
        ]
    );
}

#[test]
fn ufw_with_all_lines_needs_nothing() {
    assert!(Firewall::Ufw(COMPLETE.into()).missing(&OTHER).is_empty());
}

#[test]
fn a_wider_ufw_rule_is_enough_and_a_rule_for_one_port_is_not() {
    let wide = COMPLETE.replace("ALLOW       10.0.0.2", "ALLOW       10.0.0.0/24");
    assert!(Firewall::Ufw(wide).missing(&OTHER).is_empty());
    let one_port = COMPLETE.replace("Anywhere                   ALLOW       10.0.0.2", "6443/tcp                   ALLOW       10.0.0.2");
    assert_eq!(Firewall::Ufw(one_port).missing(&OTHER), ["sudo ufw allow from 10.0.0.2"]);
}

#[test]
fn a_ufw_rule_that_denies_allows_nothing() {
    let denied = COMPLETE.replace("ALLOW       10.0.0.2", "DENY        10.0.0.2");
    assert_eq!(Firewall::Ufw(denied).missing(&OTHER), ["sudo ufw allow from 10.0.0.2"]);
}

#[test]
fn firewalld_needs_the_sources_it_does_not_trust_yet() {
    let missing = Firewall::Firewalld("10.0.0.2 10.42.0.0/16".into()).missing(&OTHER);
    assert_eq!(missing, ["sudo firewall-cmd --permanent --zone=trusted --add-source=10.43.0.0/16", "sudo firewall-cmd --reload"]);
    assert!(Firewall::Firewalld("10.0.0.0/24 10.42.0.0/16 10.43.0.0/16".into()).missing(&OTHER).is_empty());
}
