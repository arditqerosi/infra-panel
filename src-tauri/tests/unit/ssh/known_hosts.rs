use super::*;

const KEY_A: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILM+rvN+ot98qgEN796jTiQfZfG1KaT0PtFDJ/XFSqti";
const KEY_B: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIB9dG4kjRhQTtWTVzd2t27+t0DEHBPW7iOD23TUiYLio";

#[test]
fn a_remembered_key_is_not_replaced_by_an_import() {
    let lines = ["[a]:22 SHA256:other", "[b]:22 SHA256:b", "broken", "[c]:22 x y"].map(str::to_string);
    assert_eq!(with_missing("[a]:22 SHA256:a\n", &lines), "[a]:22 SHA256:a\n[b]:22 SHA256:b\n");
}

#[test]
fn remembers_the_first_key_and_refuses_another() {
    let file = std::env::temp_dir().join(format!("known-hosts-{}", uuid::Uuid::new_v4()));
    let a = PublicKey::from_openssh(KEY_A).unwrap();
    let b = PublicKey::from_openssh(KEY_B).unwrap();

    assert!(check_in(&file, "203.0.113.10", 22, &a).is_ok());
    assert!(check_in(&file, "203.0.113.10", 22, &a).is_ok());
    let refused = check_in(&file, "203.0.113.10", 22, &b).unwrap_err();
    assert!(refused.contains("has changed"), "{refused}");
    // Another port is another server.
    assert!(check_in(&file, "203.0.113.10", 2222, &b).is_ok());

    forget_in(&file, "203.0.113.10", 22);
    assert!(check_in(&file, "203.0.113.10", 22, &b).is_ok());
    assert!(check_in(&file, "203.0.113.10", 2222, &b).is_ok());
    std::fs::remove_file(file).unwrap();
}
