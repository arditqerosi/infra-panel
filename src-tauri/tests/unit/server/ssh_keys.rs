use super::*;

pub const ANN: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIJdD7y3aLq454yWBdwLWbieU1ebz9/cu7/QEXn9OIeZJ ann@laptop";
pub const BOB: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIIHUztnuTvCEQcEBEtZHSJBCe2lNLuMQVALrX+7Xh9sP bob";

#[test]
fn adds_and_removes_one_line_and_keeps_the_rest() {
    let text = format!("# team\nfrom=\"10.0.0.0/8\",command=\"echo ssh-x\" {ANN}\n\nnot a key");
    let keys = list(&text, None);
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].comment, "ann@laptop");
    assert!(with_key(&text, ANN).unwrap_err().contains("already"));
    let both = with_key(&text, &format!(" {BOB}\n")).unwrap();
    assert_eq!(both, format!("{text}\n{BOB}\n"));

    let (ann, bob) = (keys[0].fingerprint.clone(), list(BOB, None)[0].fingerprint.clone());
    assert_eq!(without_key(&both, &bob, Some(&ann), false).unwrap(), format!("{text}\n"));
    assert!(without_key(&both, &ann, Some(&ann), false).unwrap_err().contains("This app"));
    assert!(without_key(&both, &ann, None, false).is_err());
    assert!(without_key(&both, &ann, None, true).is_ok());
    assert!(without_key(BOB, &ann, None, true).unwrap_err().contains("no longer"));
}

#[test]
fn a_private_key_is_never_sent() {
    assert!(with_key("", "-----BEGIN OPENSSH PRIVATE KEY-----\nabc").unwrap_err().contains("private half"));
    assert!(with_key("", "hello").is_err());
    assert!(with_key("", &format!("{ANN}\n{BOB}")).is_err());
}
