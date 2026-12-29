use super::*;

fn ip(text: &str) -> IpAddr {
    text.parse().unwrap()
}

const PAGE: Answer = Answer::Answers { status: 200 };

fn refused() -> Answer {
    Answer::Refuses { why: "403 Forbidden".into() }
}

fn outside(from: From, https: Answer) -> Outside {
    Outside { https, http: refused(), alive: true, ..Outside::not_known(ip("203.0.113.24"), from, String::new()) }
}

#[test]
fn only_public_addresses_are_asked_from_outside() {
    let own = [ip("203.0.113.24"), ip("2001:db8::24")];
    let named = [ip("10.8.0.1"), ip("203.0.113.24"), ip("104.16.0.1"), ip("fd00::1"), ip("fe80::1"), ip("100.64.0.1")];
    assert_eq!(others(&own, &named), [ip("104.16.0.1")]);
}

#[test]
fn off_the_vpn_a_proven_domain_stays_private_only_while_it_is_closed() {
    let state = |https, inside, was| state_of(&decide(vec![outside(From::Here, https)], inside), was, None).0;
    assert_eq!(state(refused(), None, true), Verdict::VpnOnly);
    assert_eq!(state(refused(), None, false), Verdict::Unknown);
    assert_eq!(state(PAGE, None, true), Verdict::Public);
    assert_eq!(state(Answer::NotKnown { why: String::new() }, None, true), Verdict::Unknown);
    assert_eq!(state(refused(), Some(refused()), true), Verdict::Unknown);
    let closed = decide(vec![outside(From::Here, refused())], None);
    assert_eq!(state_of(&closed, true, Some("it was refused inside too.")).0, Verdict::Unknown);
}

#[test]
fn what_this_computer_sees_is_compared_with_the_server() {
    let seen = |here: Option<Answer>, itself: Option<Answer>| compare(here.map(|a| outside(From::Here, a)), itself.map(|a| outside(From::ItSelf, a)), true).https;
    let unclear = |answer: Answer| matches!(answer, Answer::NotKnown { .. });
    assert_eq!(seen(Some(PAGE), Some(PAGE)), PAGE);
    assert_eq!(seen(Some(refused()), Some(refused())), refused());
    // A sign-in page of a hotel, and a filter that refuses.
    assert!(unclear(seen(Some(PAGE), Some(refused()))) && unclear(seen(Some(refused()), Some(PAGE))));
    // Only this computer may be blocked.
    let closed = Answer::Refuses { why: NOTHING_LISTENS.into() };
    assert!(unclear(seen(Some(closed.clone()), Some(PAGE))) && unclear(seen(Some(Answer::Silent), Some(PAGE))));
    assert_eq!(seen(Some(closed.clone()), Some(closed.clone())), closed);
    assert_eq!(seen(Some(Answer::NotKnown { why: String::new() }), Some(refused())), refused());
    assert!(unclear(seen(Some(Answer::NotKnown { why: String::new() }), Some(PAGE))));
    assert_eq!((seen(Some(PAGE), None), seen(None, Some(refused()))), (PAGE, refused()));

    // Without the server, a page is believed only when the address is reached at all.
    let gone = || Outside { alive: false, ..outside(From::Here, PAGE) };
    assert!(unclear(compare(Some(gone()), None, true).https));
    assert_eq!(compare(Some(gone()), None, false).https, PAGE);
    assert!(unclear(compare(Some(Outside { alive: false, ..outside(From::Here, refused()) }), None, true).https), "a filter refuses too");
    // Unreachable from here: only the server's own answer counts, and it proves no page.
    let no_route = Outside { alive: false, http: Answer::Silent, ..outside(From::Here, Answer::NotKnown { why: String::new() }) };
    assert_eq!(compare(Some(no_route), Some(outside(From::ItSelf, refused())), true).from, From::ItSelf);
}

#[test]
fn a_refusal_counts_also_when_ssh_is_not_reachable() {
    let here = Outside { alive: false, ..outside(From::Here, refused()) };
    let itself = Outside::not_known(ip("203.0.113.24"), From::ItSelf, String::new());
    assert_eq!(decide(vec![compare(Some(here), Some(itself), false)], Some(PAGE)).verdict, Verdict::VpnOnly);
}

#[test]
fn dns_may_change_only_after_a_real_refusal() {
    assert!(rule_is_live(&[outside(From::Here, refused())]));
    let nothing = || Answer::Refuses { why: NOTHING_LISTENS.into() };
    assert!(!rule_is_live(&[Outside { http: nothing(), ..outside(From::Here, nothing()) }]), "no website runs there");
    assert!(!rule_is_live(&[outside(From::Here, refused()), outside(From::Here, PAGE)]) && !rule_is_live(&[]));
}

#[test]
fn the_folder_that_compose_writes_on_its_containers() {
    for (deploy_path, file, folder) in [("/srv/app", "compose.yml", "/srv/app"), ("/srv/app/", "docker/compose.yml", "/srv/app/docker"), ("~/app", "/etc/x/c.yml", "/etc/x"), ("/srv", "/c.yml", "/")] {
        assert_eq!(compose_folder(deploy_path, file), folder);
    }
}

#[tokio::test]
async fn an_answer_of_another_address_never_counts_as_closed() {
    // Nothing listens on these ports of the loopback address, or something else does.
    let domain = Domain { paths: vec![], ..crate::vpn::domain::tests::domain() };
    let found = ask_other(&domain, ip("127.0.0.9"), None).await;
    assert!(!matches!(found.https, Answer::Refuses { .. } | Answer::Silent));
}

#[test]
fn a_closed_node_counts_only_when_the_cluster_is_reached() {
    let silent = || Outside { address: ip("203.0.113.30"), https: Answer::Silent, http: Answer::Silent, alive: false, ..outside(From::Here, refused()) };
    let verdict = |mut own: Vec<Outside>| {
        reached_together(&mut own);
        decide(own, Some(PAGE)).verdict
    };
    assert_eq!(verdict(vec![outside(From::Here, refused()), silent()]), Verdict::VpnOnly);
    assert_eq!(verdict(vec![silent()]), Verdict::Unknown);
    assert_eq!(verdict(vec![outside(From::Here, refused()), Outside { address: ip("2001:db8::1"), ..silent() }]), Verdict::Unknown);
}

#[test]
fn a_path_that_the_application_refuses_proves_nothing() {
    let path = probe::AskedPath { path: "/api".into(), https: refused(), http: Answer::OnlyHttps };
    let mut all = vec![Outside { paths: vec![path], ..outside(From::Here, refused()) }];
    assert!(doubt_refused_inside(&mut all, &["/other".into()]).is_none());
    assert_eq!(decide(all.clone(), Some(PAGE)).verdict, Verdict::VpnOnly);
    assert!(doubt_refused_inside(&mut all, &["/api".into()]).is_some());
    assert_eq!(decide(all, Some(PAGE)).verdict, Verdict::Unknown);
}
