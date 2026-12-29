use super::*;
use crate::vpn::model::tests::gateway;

fn device() -> Device {
    Device { id: "d1".into(), gateway_id: "g1".into(), name: "Laptop".into(), address: "10.8.0.2".into(), expires_at: String::new(), removing: false, created_at: String::new() }
}

fn test(reached: bool) -> ConnectionTest {
    ConnectionTest { address: Some("10.8.0.2".into()), reached, ms: None, ping_error: None, seen: None, gateway_error: None, connected: false }
}

fn listed(id: &str, address: &str) -> Result<Option<Vec<Connected>>, String> {
    Ok(Some(vec![Connected { device_id: id.into(), from: String::new(), address: address.into(), since: None }]))
}

#[test]
fn connected_only_when_both_ends_agree() {
    assert!(test(true).with_gateway(&device(), listed("d1", "10.8.0.2")).connected);
    assert!(!test(false).with_gateway(&device(), listed("d1", "10.8.0.2")).connected);
    for answer in [listed("d2", "10.8.0.2"), listed("d1", "10.8.0.9"), Ok(None), Err("no answer".into())] {
        assert!(!test(true).with_gateway(&device(), answer).connected);
    }
    assert_eq!(test(true).with_gateway(&device(), Ok(None)).seen, None);
    assert_eq!(test(true).with_gateway(&device(), Err("no answer".into())).gateway_error.as_deref(), Some("no answer"));
}

#[tokio::test]
async fn without_a_vpn_this_computer_is_not_in_the_range() {
    let mut gateway = gateway();
    // A range for documentation: no network has it.
    gateway.subnet = "192.0.2.0/24".into();
    let test = look(&gateway, &Device { address: "192.0.2.2".into(), ..device() }).await.unwrap();
    assert_eq!((test.address, test.reached), (None, false));
}

#[test]
fn time_of_an_answer() {
    assert_eq!(read_ms("64 bytes from 10.8.0.1: icmp_seq=0 ttl=64 time=21.345 ms"), Some(21.345));
    assert_eq!(read_ms("Reply from 10.8.0.1: bytes=32 time<1ms TTL=64"), Some(1.0));
    assert_eq!(read_ms("Antwort von 10.8.0.1: Bytes=32 Zeit=4ms TTL=64"), None);
}

#[test]
fn which_program_is_looked_for() {
    let home = Path::new("/Users/x");
    assert!(places(Program::Connect, "macos", home).contains(&PathBuf::from("/Users/x/Applications/OpenVPN Connect.app")));
    assert!(places(Program::Tunnelblick, "windows", home).is_empty() && places(Program::Connect, "linux", home).is_empty());
    assert!(!places(Program::Gui, "windows", home).is_empty() && !takes_file(Program::Gui, "windows"));
    assert!(takes_file(Program::Connect, "macos") && !takes_file(Program::Aws, "macos") && !takes_file(Program::Connect, "windows"));
}

#[tokio::test]
async fn a_handed_over_file_is_private_and_does_not_stay() {
    let data = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let file = place_for_file(&data, "web-01-Laptop.ovpn").unwrap();
    std::fs::write(&file, "key").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for folder in [file.parent().unwrap(), &folder(&data)] {
            assert_eq!(std::fs::metadata(folder).unwrap().permissions().mode() & 0o777, 0o700);
        }
    }
    belongs_to("a", &file);
    let other = place_for_file(&data, "web-02-Laptop.ovpn").unwrap();
    std::fs::write(&other, "key").unwrap();
    belongs_to("b", &other);
    clear_file_of("a");
    assert!(!file.exists() && other.exists());
    // A new file for the same device takes the place of the earlier one.
    belongs_to("b", &place_for_file(&data, "web-02-Laptop.ovpn").unwrap());
    assert!(!other.exists());
    clear_files(&data);
    assert!(!folder(&data).exists() && data.exists());
    clear_files(&data);
    std::fs::remove_dir(&data).unwrap();
}
