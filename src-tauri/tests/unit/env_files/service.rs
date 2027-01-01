use super::*;
#[cfg(unix)]
use std::path::PathBuf;

fn secrets() -> SecretFolder {
    SecretFolder { folder: "infra/secrets".into(), templates: Some("infra/examples".into()), create: Some("infra/create.sh".into()) }
}

#[cfg(unix)]
const APP: &str = "# The shop's own settings\nDB_USER=shop\n\nDB_PASSWORD=old-pass-1\n  DATABASE_URL=postgres://shop:old-pass-1@db/shop?a=b\nnot a line\nMAIL_KEY=\n";

#[cfg(unix)]
/// The invented project `shop`, in a git repository of its own.
struct Shop {
    dir: PathBuf,
    executor: Executor,
    secrets: SecretFolder,
}

#[cfg(unix)]
impl Drop for Shop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(unix)]
impl Shop {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("deployment-shop-{}", Uuid::new_v4().simple()));
        for folder in ["infra/secrets", "infra/examples"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        let shop = Self { dir, executor: Executor::Local(Default::default()), secrets: secrets() };
        shop.git(&["init", "-q"]);
        shop.write(".gitignore", "*.env\n");
        shop.write("infra/examples/app.env.example", "DB_USER=shop\nDB_PASSWORD=change-me\nDATABASE_URL=x\nMAIL_KEY=\nPAY_ID=\nPAY_KEY=y\n");
        shop.write("infra/examples/mail.env.example", "MAIL_PASSWORD=example\n");
        shop.write("infra/secrets/app.env", APP);
        shop
    }

    fn git(&self, args: &[&str]) {
        assert!(std::process::Command::new("git").arg("-C").arg(&self.dir).args(args).status().unwrap().success());
    }

    fn write(&self, path: &str, text: &str) {
        std::fs::write(self.dir.join(path), text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.dir.join(path)).unwrap()
    }

    fn in_folder(&self) -> Vec<String> {
        let mut names: Vec<String> =
            std::fs::read_dir(self.dir.join("infra/secrets")).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    async fn list(&self) -> EnvFiles {
        self.files(|files| async move { files.list().await }).await.unwrap()
    }

    async fn files<'a, T, F: std::future::Future<Output = T>>(&'a self, run: impl FnOnce(Files<'a>) -> F) -> T {
        run(Files { executor: &self.executor, repo: self.dir.to_str().unwrap(), secrets: &self.secrets }).await
    }

    async fn put(&self, file: &str, name: &str, value: &str, replace: bool) -> Result<(), String> {
        let seen = self.list().await.files.into_iter().find(|f| f.name == file).map(|f| f.mark).unwrap_or("none".into());
        self.put_seen(file, name, value, replace, &seen).await
    }

    async fn put_seen(&self, file: &str, name: &str, value: &str, replace: bool, seen: &str) -> Result<(), String> {
        let change = Change { file, name, seen, replace };
        self.files(|files| async move { files.put(&change, value).await }).await
    }

    async fn show(&self, file: &str, name: &str) -> Result<String, String> {
        self.files(|files| async move { files.show(file, name).await }).await
    }
}

#[cfg(unix)]
fn states(file: &EnvFile) -> Vec<(&str, NameState)> {
    file.names.iter().map(|name| (name.name.as_str(), name.state)).collect()
}

#[test]
fn only_plain_names_and_values_of_one_line() {
    assert!(check_target("app.env", "DB_PASSWORD").is_ok());
    for (file, name) in [("app.txt", "A"), ("../app.env", "A"), ("a b.env", "A"), ("app.env", "A=B"), ("app.env", "1A"), ("app.env", ""), ("app.env", "A B")] {
        assert!(check_target(file, name).is_err(), "{file} {name}");
    }
    for value in ["a\nb", "a\r", "a\0", &"x".repeat(LONGEST + 1)] {
        let error = check_value(value, false).unwrap_err();
        assert!(!error.contains(value));
    }
    assert!(check_value("", false).is_ok());
    assert!(check_value("", true).is_err());
}

#[test]
fn a_generated_value_is_long_and_safe_in_an_address() {
    let value = generate();
    assert_eq!(value.len(), 48);
    assert!(value.chars().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(value, generate());
}

#[test]
fn an_answer_without_its_end_is_no_answer() {
    assert_eq!(answer("Welcome\n::skipped\n::done\n"), Some(vec!["skipped"]));
    assert_eq!(answer("::skipped\n"), None);
    assert_eq!(answer(""), None);
}

#[test]
fn a_message_never_repeats_what_a_command_wrote() {
    let executor = Executor::Local(Default::default());
    let secrets = secrets();
    let files = Files { executor: &executor, repo: "/srv/shop", secrets: &secrets };
    let lines = files.lines("DB_PASSWORD=old-pass-1\n::stop old-pass-1\n::done\n", "app.env", "DB_PASSWORD");
    assert!(!lines.unwrap_err().contains("old-pass-1"));
}

#[test]
fn the_projects_script_is_offered_only_while_files_are_missing() {
    let missing = ["create run", "file none ignored template none app.env", "name missing filled once A"];
    assert_eq!(read_list(&missing, String::new(), &secrets()).create.as_deref(), Some("'./infra/create.sh'"));
    let there = ["create run", "file file ignored template 1.2.3 app.env", "name missing filled once A"];
    assert_eq!(read_list(&there, String::new(), &secrets()).create, None);
    assert_eq!(read_list(&["folder missing", "create read"], String::new(), &secrets()).create.as_deref(), Some("sh './infra/create.sh'"));
}

#[cfg(unix)]
mod on_disk {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    #[tokio::test]
    async fn lists_states_and_no_value() {
        let shop = Shop::new();
        shop.write("infra/secrets/own.env", "TOKEN=only-here\n");
        shop.write("infra/secrets/app.env", &format!("{APP}LOCAL=1\nLOCAL=2\n"));
        let list = shop.list().await;
        assert!(!serde_json::to_string(&list).unwrap().contains("old-pass"));
        let [app, mail, own] = &list.files[..] else { panic!("{list:?}") };
        assert_eq!(
            states(app),
            [
                ("DB_USER", NameState::Same),
                ("DB_PASSWORD", NameState::Set),
                ("DATABASE_URL", NameState::Set),
                ("MAIL_KEY", NameState::Empty),
                ("PAY_ID", NameState::Missing),
                ("PAY_KEY", NameState::Missing),
                ("LOCAL", NameState::Extra),
            ]
        );
        assert_eq!((app.odd_lines, app.git, app.kind), (1, InGit::Ignored, FileKind::File));
        assert!(app.names[3].may_be_empty && app.names[4].may_be_empty && !app.names[5].may_be_empty);
        assert!(app.names[6].twice);
        assert_eq!((mail.kind, states(mail)), (FileKind::None, vec![("MAIL_PASSWORD", NameState::Missing)]));
        assert_eq!((own.has_template, states(own)), (false, vec![("TOKEN", NameState::Set)]));
    }

    #[tokio::test]
    async fn a_missing_folder_still_shows_what_is_needed() {
        let mut shop = Shop::new();
        shop.secrets.folder = "infra/wrong/".into();
        let list = shop.list().await;
        assert!(list.folder_missing);
        assert_eq!(list.folder, "infra/wrong");
        assert_eq!(list.files.len(), 2);
        assert!(list.files.iter().all(|file| file.kind == FileKind::None));
        assert!(shop.put("mail.env", "MAIL_PASSWORD", "x", false).await.unwrap_err().contains("infra/wrong"));
    }

    #[tokio::test]
    async fn setting_keeps_the_rest_of_the_file() {
        let shop = Shop::new();
        let value = r#"  a=b "$(id)" 'x' \n `ls` # € "#;
        shop.put("app.env", "DB_PASSWORD", value, true).await.unwrap();
        assert_eq!(shop.read("infra/secrets/app.env"), APP.replacen("old-pass-1", value, 1));
        assert_eq!(shop.show("app.env", "DB_PASSWORD").await.unwrap(), value);
        shop.put("app.env", "PAY_KEY", "k", false).await.unwrap();
        assert!(shop.read("infra/secrets/app.env").ends_with("MAIL_KEY=\nPAY_KEY=k\n"));
        shop.put("app.env", "DATABASE_URL", "u", true).await.unwrap();
        assert!(shop.read("infra/secrets/app.env").contains("\n  DATABASE_URL=u\n"));
        shop.put("mail.env", "MAIL_PASSWORD", "1.0", false).await.unwrap();
        assert_eq!(shop.read("infra/secrets/mail.env"), "MAIL_PASSWORD=1.0\n");
        for file in ["app.env", "mail.env"] {
            assert_eq!(std::fs::metadata(shop.dir.join("infra/secrets").join(file)).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert_eq!(shop.in_folder(), ["app.env", "mail.env"]);
    }

    #[tokio::test]
    async fn line_ends_of_windows_and_a_long_value_stay_whole() {
        let shop = Shop::new();
        shop.write("infra/secrets/app.env", "\u{feff}DB_USER=a\r\nDB_PASSWORD=b\r\n");
        assert_eq!(shop.show("app.env", "DB_USER").await.unwrap(), "a");
        let long = "x".repeat(LONGEST);
        shop.put("app.env", "DB_USER", &long, true).await.unwrap();
        shop.put("app.env", "PAY_KEY", "k", false).await.unwrap();
        assert_eq!(shop.read("infra/secrets/app.env"), format!("\u{feff}DB_USER={long}\r\nDB_PASSWORD=b\r\nPAY_KEY=k\r\n"));
    }

    #[tokio::test]
    async fn the_end_of_a_pasted_key_is_not_a_name() {
        let shop = Shop::new();
        shop.write("infra/secrets/app.env", "DB_PASSWORD=old\n-----BEGIN KEY-----\nab+cd/old\nQkTailOfTheKey==\n");
        shop.write("infra/secrets/.prod.env", "A=old\n");
        let list = shop.list().await;
        assert!(!format!("{list:?}").contains("QkTail"));
        assert_eq!(list.files.iter().map(|file| (file.name.as_str(), file.odd_lines)).collect::<Vec<_>>(), [(".prod.env", 0), ("app.env", 3), ("mail.env", 0)]);
        shop.write("infra/secrets/jobs.env", "no\nQkTailOfTheKey==old\n");
        let places = shop.files(|files| async move { files.places("app.env", "DB_PASSWORD").await }).await.unwrap();
        assert_eq!((places.found.len(), places.unread), (1, vec!["jobs.env".to_string()]));
    }

    /// Every refusal leaves the folder as it was.
    async fn refused(shop: &Shop, file: &str, name: &str, replace: bool, why: &str) {
        let before = shop.in_folder();
        let error = shop.put(file, name, "new-value", replace).await.unwrap_err();
        assert!(error.contains(why), "{error}");
        assert!(!error.contains("old-pass") && !error.contains("new-value"), "{error}");
        assert_eq!(shop.in_folder(), before);
        assert_eq!(shop.read("infra/secrets/app.env"), APP);
    }

    #[tokio::test]
    async fn refuses_what_git_could_take() {
        let shop = Shop::new();
        shop.write(".gitignore", "");
        refused(&shop, "app.env", "DB_PASSWORD", true, "infra/secrets/*.env").await;
        shop.write(".gitignore", "*.env\n!app.env\n");
        refused(&shop, "app.env", "DB_PASSWORD", true, "infra/secrets/*.env").await;
        // The new file has another name until it replaces the old one.
        shop.write(".gitignore", "app.env\n");
        refused(&shop, "app.env", "DB_PASSWORD", true, "infra/secrets/*.env").await;
        shop.write(".gitignore", "*.env\n");
        shop.git(&["add", "-f", "infra/secrets/app.env"]);
        refused(&shop, "app.env", "DB_PASSWORD", true, "is in git").await;
        std::fs::remove_dir_all(shop.dir.join(".git")).unwrap();
        refused(&shop, "app.env", "DB_PASSWORD", true, "Git does not say").await;
    }

    #[tokio::test]
    async fn refuses_what_the_person_did_not_see() {
        let shop = Shop::new();
        refused(&shop, "app.env", "DB_PASSWORD", false, "has a value already").await;
        refused(&shop, "app.env", "UNKNOWN", false, "not in app.env").await;
        refused(&shop, "other.env", "A", false, "not in other.env").await;
        let seen = shop.list().await.files[0].mark.clone();
        let other = APP.replace("old-pass-1", "old-pass-2");
        shop.write("infra/secrets/app.env", &other);
        let error = shop.put_seen("app.env", "DB_PASSWORD", "x", true, &seen).await.unwrap_err();
        assert!(error.contains("changed meanwhile"), "{error}");
        assert_eq!(shop.read("infra/secrets/app.env"), other);
        assert!(shop.put_seen("app.env", "DB_PASSWORD", "x", true, "").await.is_err());
        shop.write("infra/secrets/app.env", "DB_PASSWORD=old-pass-1\nDB_PASSWORD=old-pass-2\n");
        assert!(shop.put("app.env", "DB_PASSWORD", "x", true).await.unwrap_err().contains("more than once"));
        assert!(shop.show("app.env", "DB_PASSWORD").await.unwrap_err().contains("more than once"));
    }

    #[tokio::test]
    async fn links_do_not_lead_anywhere() {
        let mut shop = Shop::new();
        let outside = Shop::new();
        symlink(outside.dir.join("infra/secrets/app.env"), shop.dir.join("infra/secrets/mail.env")).unwrap();
        assert_eq!(shop.list().await.files[1].kind, FileKind::Link);
        assert!(shop.show("mail.env", "DB_PASSWORD").await.unwrap_err().contains("is a link"));
        assert!(shop.put("mail.env", "DB_PASSWORD", "x", true).await.unwrap_err().contains("is a link"));
        symlink(outside.dir.join("infra/secrets"), shop.dir.join("infra/out")).unwrap();
        shop.secrets.folder = "infra/out".into();
        let error = shop.files(|files| async move { files.list().await }).await.unwrap_err();
        assert!(error.contains("out of the repository"), "{error}");
        assert!(shop.show("app.env", "DB_PASSWORD").await.is_err());
        assert!(shop.put_seen("app.env", "DB_PASSWORD", "x", true, "none").await.is_err());
        assert_eq!(outside.read("infra/secrets/app.env"), APP);
    }

    #[tokio::test]
    async fn names_where_the_old_value_is_too() {
        let shop = Shop::new();
        shop.write("infra/secrets/jobs.env", "A=other\nB=old-pass-1\n");
        let places = shop.files(|files| async move { files.places("app.env", "DB_PASSWORD").await }).await.unwrap();
        let found: Vec<_> = places.found.iter().map(|place| (place.file.as_str(), place.name.as_str())).collect();
        assert_eq!(found, [("app.env", "DATABASE_URL"), ("jobs.env", "B")]);
        assert_eq!(places.unread, Vec::<String>::new());
    }

    /// The value and then the connection is gone: nothing is written, nothing stays.
    #[tokio::test]
    async fn half_a_value_is_not_written() {
        let shop = Shop::new();
        let seen = shop.list().await.files[0].mark.clone();
        let repo = shop.executor.path(shop.dir.to_str().unwrap());
        let place = Place { repo, folder: "infra/secrets", templates: "infra/examples" };
        let command = script::put(&place, "app.env", "DB_PASSWORD", &seen, true, ".deployment-app-x.env");
        for sent in ["", "new-val", "new-value\n", "new-value\nen"] {
            let output = shop.executor.run_with_input(&command, sent.as_bytes()).await.unwrap();
            assert_eq!(answer(&output.stdout).unwrap(), ["stop cut"]);
            assert_eq!(shop.read("infra/secrets/app.env"), APP);
            assert_eq!(shop.in_folder(), ["app.env"]);
        }
    }
}
