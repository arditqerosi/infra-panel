use super::*;

const SIMULATED: &str = "Reading package lists...\nThe following packages have been kept back:\n  grub-pc linux-generic\n  tar\nThe following NEW packages will be installed:\n  libnew1\nThe following packages will be upgraded:\n  openssl\n1 upgraded\n\
Inst openssl [3.0.1] (3.0.2 Ubuntu:24.04/noble-security [amd64])\nInst libnew1 (1.0 Debian:12/stable [amd64])\nInst docker.io [20] (24 Ubuntu:24.04/noble-updates [amd64]) []\nConf openssl (3.0.2)\n";

fn output(parts: [&str; 5]) -> String {
    parts.join(&format!("\n{SECTION}\n"))
}

#[test]
fn a_plan_names_what_changes_and_what_does_not() {
    let docker = "yes\n/web\talways\trunning\n/tool\tno\trunning";
    let plan = read_plan(&output(["unattended-upgr", "", SIMULATED, "", docker]), "").unwrap();
    assert_eq!(plan.held_back, ["grub-pc", "linux-generic", "tar"]);
    assert_eq!(plan.packages[0], Package { name: "openssl".into(), from: Some("3.0.1".into()), to: "3.0.2".into(), security: true });
    assert_eq!((plan.packages[1].from.as_deref(), plan.packages[1].security), (None, false));
    assert_eq!(plan.docker.unwrap().running.len(), 2);
    assert!(plan.waits_for.unwrap().contains("unattended-upgrades"));

    let without = SIMULATED.replace("docker.io", "vim");
    assert_eq!(read_plan(&output(["", "", &without, "", docker]), "").unwrap().docker, None);
}

#[test]
fn trouble_is_told_apart() {
    let broken = "E: Unmet dependencies. Try 'apt --fix-broken install'\nE: failed";
    assert!(read_plan(&output(["", "", broken, "", ""]), "").unwrap_err().contains("Unmet dependencies"));
    // That is repaired first, so it is no reason to refuse.
    let plan = read_plan(&output(["", "vim", broken, "/usr has 3 MB free", ""]), "W: no key").unwrap();
    assert_eq!(plan.half_installed, ["vim"]);
    assert_eq!(plan.no_space.as_deref(), Some("/usr has 3 MB free"));
    assert_eq!(plan.warning.as_deref(), Some("W: no key"));
}

#[test]
fn only_one_run_per_server() {
    assert!(claim("one-run") && !claim("one-run") && is_running("one-run"));
    assert_eq!(upkeep::doing("one-run"), Some("Updates are being installed on this server"));
    RUNS.release("one-run");
    assert!(!is_running("one-run"));
}
