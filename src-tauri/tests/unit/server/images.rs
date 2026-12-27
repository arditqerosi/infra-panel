use super::*;

#[test]
fn images_of_containers_are_not_offered() {
    let found = read_space(&format!(
        "Images\t3GB\t1GB (33%)\nBuild Cache\t2GB\t2GB\n{SECTION}\nsha256:a\n{SECTION}\nsha256:a\tshop\tlatest\t2GB\t2 days ago\nsha256:b\t<none>\t<none>\t1GB\t3 weeks ago\nsha256:c\tredis\t7\t40MB\t3 weeks ago\n"
    ));
    assert_eq!(found.space.len(), 2);
    assert_eq!(found.unused.iter().map(|i| i.name.as_deref()).collect::<Vec<_>>(), vec![None, Some("redis:7")]);
}

#[test]
fn an_image_name_cannot_leave_the_script() {
    assert!(is_image_name("ghcr.io:443/acme/app_1@sha256:ab"));
    for name in ["", "-v", "a b", "a'b", "a$(id)", "a\nb"] {
        assert!(!is_image_name(name), "{name}");
    }
}

#[test]
fn a_failed_image_is_not_shown_as_clean() {
    let scans = read_scan(&format!(
        "Downloading the scanner...\r\n{IMAGE}web\r\n{FOUND}HIGH|CVE-1|curl|1|2|A | title\r\n{FOUND}CRITICAL|CVE-2|ssl|1||\r\n{FOUND}HIGH|CVE-1|curl|1|2|A | title\r\n{IMAGE}db\r\nno space left\r\n{FAILED}Not scanned.\r\n{IMAGE}ok\r\n"
    ));
    assert_eq!(scans.len(), 3);
    assert_eq!(scans[0].vulnerabilities.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), vec!["CVE-2", "CVE-1"]);
    assert_eq!(scans[0].vulnerabilities[1].title, "A | title");
    assert_eq!(scans[1].error.as_deref(), Some("Not scanned. no space left"));
    assert_eq!(scans[2], ImageScan { image: "ok".into(), ..Default::default() });
}
