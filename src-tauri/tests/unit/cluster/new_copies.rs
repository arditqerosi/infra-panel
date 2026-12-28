use super::*;
use crate::k8s::copying::Way;

#[test]
fn only_a_database_whose_main_copy_is_elsewhere_gets_a_new_one() {
    let database = |name: &str, main: Option<&str>| Copied {
        way: Way::Postgres,
        namespace: "shop".into(),
        name: name.into(),
        main: main.map(str::to_string),
        on: Default::default(),
        ready: 2,
        wanted: 3,
        waits: true,
        state: None,
    };
    let volume = |claim: &str, by: Option<&str>| LocalVolume { claim: claim.into(), size: None, managed_by: by.map(str::to_string) };
    let volumes = [
        volume("shop/a-1", Some("Cluster a")),
        volume("shop/b-1", Some("Cluster b")),
        volume("shop/c-1", Some("Cluster c")),
        volume("other/a-1", Some("Cluster a")),
        volume("shop/files", None),
    ];
    let databases = [database("a", Some("n2")), database("b", Some("n1")), database("c", None)];
    assert_eq!(claims_for(&volumes, &databases, |d| d.goes_on_without("n1")), ["shop/a-1"]);
}
