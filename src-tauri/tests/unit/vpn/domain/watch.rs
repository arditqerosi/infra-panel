use super::*;
use crate::vpn::domain::tests::domain;

#[test]
fn tells_once_that_a_private_domain_is_open() {
    let at = |state, was_private, told| Domain { state: Some(state), was_private, told, ..domain() };
    assert!(opened(&at(Verdict::Public, true, false)));
    assert!(!opened(&at(Verdict::Public, true, true)));
    assert!(!opened(&at(Verdict::Public, false, false)), "the rule is still on its way");
    assert!(!opened(&at(Verdict::Unknown, true, false)));
}
