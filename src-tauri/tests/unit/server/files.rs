use super::*;

#[test]
fn paths_are_joined_once() {
    assert_eq!(join("/", "etc"), "/etc");
    assert_eq!(join("/srv/app", ".env"), "/srv/app/.env");
    assert_eq!(file_name("/srv/app/.env"), ".env");
}

#[test]
fn a_new_name_stays_in_its_folder() {
    assert_eq!(child("/srv/", "a b").unwrap(), "/srv/a b");
    for bad in ["", " ", ".", "..", "a/b", "../x"] {
        assert!(child("/srv", bad).is_err(), "{bad}");
    }
}
