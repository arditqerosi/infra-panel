use super::*;

#[test]
fn an_id_cannot_lead_somewhere_else() {
    assert!(check_id("123").is_ok() && check_id("{17ac964b-b6b2}").is_ok());
    for bad in ["", "..", "1/../2", "1?x=y", "1#"] {
        assert!(check_id(bad).is_err(), "{bad}");
    }
}
