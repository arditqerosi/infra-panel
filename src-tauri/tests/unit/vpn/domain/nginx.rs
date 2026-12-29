use super::*;

const DOMAIN: &str = "staging.example.com";
const RANGE: &str = "10.8.0.0/24";
const SITE: &str = r#"# server { server_name staging.example.com; }
map $http_upgrade $up { default "a;}{"; }
server {
    listen 443 ssl; server_name staging.example.com; root /srv;
    location ~ ^/x{1,2}$ { return 200 "${host} }"; }
}
server {
	listen 80;
	server_name staging.example.com
	            www.staging.example.com;
	return 301 https://$host$request_uri;
}
server { server_name example.com; location / { deny all; } }
"#;

#[test]
fn the_rule_goes_into_every_block_of_the_domain_and_out_again() {
    // `{1,2}` in a pattern without quotes is no block for nginx either: it needs quotes.
    let site = SITE.replace("^/x{1,2}$", "\"^/x{1,2}$\"");
    let added = add(&site, DOMAIN, RANGE, &|_| false).unwrap();
    assert_eq!((added.changed, added.ready, added.also.clone()), (2, 0, vec!["www.staging.example.com".to_string()]));
    assert_eq!(added.text.matches("allow 10.8.0.0/24;").count(), 2);
    assert!(added.text.contains(&format!("{END}\n     root /srv;")), "the rest of the line is not in the comment\n{}", added.text);
    let again = add(&added.text, DOMAIN, RANGE, &|_| false).unwrap();
    assert_eq!((again.changed, again.ready), (0, 2));
    assert!(add(&added.text, DOMAIN, "10.9.0.0/24", &|_| false).is_ok_and(|edit| (edit.changed, edit.foreign) == (0, 2)), "the lines of another gateway");

    let gone = take_away(&added.text, DOMAIN).unwrap();
    let words = |text: &str| text.split_whitespace().map(String::from).collect::<Vec<_>>();
    assert_eq!((gone.changed, words(&gone.text)), (2, words(&site)));
    assert!(take_away(&added.text.replacen("deny all;\n    # End", "deny all;\n    return 200;\n    # End", 1), DOMAIN).is_err());
}

#[test]
fn what_it_does_not_understand_is_left_alone() {
    assert!(add("server { server_name staging.example.com; location /a { allow 1.2.3.4; } }", DOMAIN, RANGE, &|_| false).is_err());
    for broken in ["server { server_name staging.example.com;", "}", "server { server_name \"x; }", "content_by_lua_block { }"] {
        assert!(add(broken, DOMAIN, RANGE, &|_| false).is_err(), "{broken}");
    }
    assert_eq!(add("server { server_name *.example.com ~^staging; }", DOMAIN, RANGE, &|_| false).unwrap().changed, 0);
}

#[cfg(unix)]
#[test]
fn a_plan_for_the_files_of_the_server() {
    let file = |path: &str, text: &str| File { path: path.into(), loaded_as: path.into(), sha: "s".into(), text: text.into() };
    let block = "server { server_name staging.example.com; }";
    let first = plan_files(vec![file("/etc/nginx/sites-available/a", block)], DOMAIN, RANGE).unwrap();
    assert!(!first.plan.on && first.plan.changes[0].before.is_empty() && first.plan.changes[0].after.contains(RANGE));
    let then = plan_files(vec![file("/etc/nginx/sites-available/a", &first.files[0].1)], DOMAIN, RANGE).unwrap();
    assert!(then.plan.on && then.plan.changes[0].after.is_empty());
    assert!(plan_files(vec![file("/srv/app/nginx.conf", block)], DOMAIN, RANGE).is_err_and(|e| e.contains("a project may write it")));
    assert!(plan_files(vec![file("/etc/nginx/a", &format!("# \u{FFFD}\n{block}"))], DOMAIN, RANGE).is_err(), "it would be written back damaged");
    assert!(plan_files(vec![file("/etc/nginx/a", "server { }")], DOMAIN, RANGE).is_err());
    for script in [LOOK.to_string(), change_script(&first.files)] {
        let output = std::process::Command::new("sh").args(["-n", "-c", &script]).output().unwrap();
        assert!(output.status.success(), "{}\n{script}", String::from_utf8_lossy(&output.stderr));
    }
    assert!(read_files("file=s c2VydmVy L2E= /etc/nginx/a b\nend").is_ok_and(|all| all[0].path == "/etc/nginx/a b" && all[0].text == "server"));
    assert!(read_files("file=s c2VydmVy L2E= /etc/nginx/a").is_err() && read_files("none").is_err());
}

#[test]
fn rules_in_files_that_a_block_takes_in_are_found() {
    let file = |path: &str, text: &str| File { path: path.into(), loaded_as: path.into(), sha: "s".into(), text: text.into() };
    let site = file("/etc/nginx/site", "server { server_name staging.example.com; location / { include snippets/*.conf; } }");
    let plan = |text: &str| plan_files(vec![site.clone(), file("/etc/nginx/snippets/a.conf", "include more;"), file("/etc/nginx/more", text)], DOMAIN, RANGE);
    assert!(plan("gzip on;").is_ok());
    assert!(plan("deny 1.2.3.4;").is_err_and(|e| e.contains("snippets/*.conf")));
    assert!(plan("content_by_lua_block { }").is_err());
}

#[test]
fn the_lines_of_an_earlier_gateway_can_be_taken_away() {
    let file = |text: &str| File { path: "/etc/nginx/a".into(), loaded_as: "/etc/nginx/a".into(), sha: "s".into(), text: text.into() };
    let old = add("server { server_name staging.example.com; }", DOMAIN, "10.9.0.0/24", &|_| false).unwrap().text;
    let plan = plan_files(vec![file(&old)], DOMAIN, RANGE).unwrap().plan;
    assert!(plan.on && plan.changes[0].before == "allow 10.9.0.0/24;\ndeny all;" && plan.notes[0].contains("another gateway"));
}

/// Runs the script itself, with an `nginx` and a `systemctl` that only pretend.
#[cfg(unix)]
#[test]
fn a_change_that_was_cut_off_can_run_again() {
    let folder = std::env::temp_dir().join(format!("nginx-rule-{}", uuid::Uuid::new_v4()));
    let at = |name: &str| folder.join(name);
    std::fs::create_dir_all(at("state")).unwrap();
    for (name, text) in [("nginx", "#!/bin/sh\n! grep -q nonsense \"$SITE\"\n"), ("systemctl", "#!/bin/sh\ntrue\n"), ("sha256sum", "#!/bin/sh\nshasum -a 256\n")] {
        std::fs::write(at(name), text).unwrap();
        std::process::Command::new("chmod").arg("+x").arg(at(name)).status().unwrap();
    }
    let site = at("site.conf");
    let sha = |text: &str| {
        std::fs::write(at("x"), text).unwrap();
        String::from_utf8(std::process::Command::new("shasum").args(["-a", "256"]).arg(at("x")).output().unwrap().stdout).unwrap()[..64].to_string()
    };
    let run = |old: &str, new: &str| {
        let file = File { path: site.display().to_string(), loaded_as: String::new(), sha: sha(old), text: old.into() };
        let script = change_script(&[(file, new.to_string())]).replace(FOLDER, &at("state").display().to_string());
        let path = format!("{}:{}", folder.display(), std::env::var("PATH").unwrap());
        let output = std::process::Command::new("sh").args(["-c", &format!("fail() {{ echo \"$1\"; exit 1; }}\n{script}")]).env("PATH", path).env("SITE", &site).output().unwrap();
        (output.status.success(), String::from_utf8(output.stdout).unwrap())
    };
    let now = || std::fs::read_to_string(&site).unwrap();
    std::fs::write(&site, "one").unwrap();
    assert!(run("one", "two").0 && now() == "two");
    assert!(run("one", "two").0, "the answer was lost, so it runs again");
    let refused = run("two", "nonsense");
    assert!(!refused.0 && refused.1.contains("earlier files are back") && now() == "two");
    assert!(run("one", "three").1.contains("changed since you looked") && now() == "two");
    // It was cut off after it had begun to write.
    for (name, text) in [("state/old.0", "two"), ("state/path.0", site.to_str().unwrap()), ("state/unfinished", "")] {
        std::fs::write(at(name), text).unwrap();
    }
    std::fs::write(&site, "tw").unwrap();
    assert!(run("two", "three").0 && now() == "three");
    assert_eq!(std::fs::read_dir(at("state")).unwrap().count(), 0, "nothing is left");
    std::fs::remove_dir_all(&folder).unwrap();
}
