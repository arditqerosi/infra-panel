//! This computer: which program can connect, handing it a file, and whether it is connected.

use crate::vpn::gateway::state::Connected;
use crate::vpn::model::{Device, Gateway};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime};
use tokio::process::Command;

/// Long enough to press the buttons in the other program.
const KEEP_FILE: Duration = Duration::from_secs(10 * 60);
const LOOK_AT_CLOCK_EVERY: Duration = Duration::from_secs(20);

/// The folder of the file that a device was given last, by the id of the device.
static HANDED_OVER: LazyLock<Mutex<HashMap<String, PathBuf>>> = LazyLock::new(Default::default);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Program {
    Connect,
    Tunnelblick,
    /// Only for the VPN service of Amazon. It is looked for to say so.
    Aws,
    /// The program of the OpenVPN community for Windows.
    Gui,
    /// The command of Linux.
    Openvpn,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Client {
    pub program: Program,
    pub installed: bool,
    /// The app can give it the file. Otherwise the person imports it.
    pub takes_file: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ThisComputer {
    /// Suggested as the name of the device.
    pub name: String,
    pub clients: Vec<Client>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConnectionTest {
    /// The address of this computer in the range of the VPN. Another one than that of the device
    /// means another file, or another network with the same range.
    pub address: Option<String>,
    /// The gateway answered through the VPN.
    pub reached: bool,
    pub ms: Option<f64>,
    /// Why the gateway could not be asked whether it answers.
    pub ping_error: Option<String>,
    /// The gateway lists the device. `None` = it was not asked, or did not say.
    pub seen: Option<bool>,
    pub gateway_error: Option<String>,
    pub connected: bool,
}

/// Where a program is on this system, in the order in which it is looked for.
fn places(program: Program, system: &str, home: &Path) -> Vec<PathBuf> {
    let mac = |names: &[&str]| names.iter().flat_map(|name| [Path::new("/Applications").join(name), home.join("Applications").join(name)]).collect();
    match (system, program) {
        ("macos", Program::Connect) => mac(&["OpenVPN Connect.app", "OpenVPN Connect/OpenVPN Connect.app"]),
        ("macos", Program::Tunnelblick) => mac(&["Tunnelblick.app"]),
        ("macos", Program::Aws) => mac(&["AWS VPN Client/AWS VPN Client.app", "AWS VPN Client.app"]),
        ("windows", Program::Connect) => vec![r"C:\Program Files\OpenVPN Connect".into()],
        ("windows", Program::Gui) => vec![r"C:\Program Files\OpenVPN\bin\openvpn-gui.exe".into()],
        ("windows", Program::Aws) => vec![r"C:\Program Files\Amazon\AWS VPN Client".into()],
        ("linux", Program::Openvpn) => ["/usr/sbin/openvpn", "/usr/bin/openvpn", "/usr/local/sbin/openvpn"].map(PathBuf::from).into(),
        _ => Vec::new(),
    }
}

fn find(program: Program) -> Option<PathBuf> {
    let home = dirs::home_dir().unwrap_or_default();
    places(program, std::env::consts::OS, &home).into_iter().find(|place| place.exists())
}

/// Without a console window that flashes on Windows.
fn quiet(name: &str) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(name);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    command
}

async fn computer_name() -> String {
    let (command, args): (_, &[&str]) = if cfg!(target_os = "macos") { ("scutil", &["--get", "ComputerName"]) } else { ("hostname", &[]) };
    let output = quiet(command).args(args).output().await;
    output.ok().filter(|output| output.status.success()).map(|output| String::from_utf8_lossy(&output.stdout).trim().chars().take(60).collect()).unwrap_or_default()
}

pub async fn this_computer() -> ThisComputer {
    let clients = [Program::Connect, Program::Tunnelblick, Program::Gui, Program::Openvpn, Program::Aws]
        .into_iter()
        .filter(|program| !places(*program, std::env::consts::OS, Path::new("/")).is_empty())
        .map(|program| Client { program, installed: find(program).is_some(), takes_file: takes_file(program, std::env::consts::OS) })
        .collect();
    ThisComputer { name: computer_name().await, clients }
}

/// Only what was tried. Elsewhere the file might open in another program that knows `.ovpn`.
fn takes_file(program: Program, system: &str) -> bool {
    system == "macos" && matches!(program, Program::Connect | Program::Tunnelblick)
}

/// Opens the program, with a file when there is one.
pub async fn open(program: Program, file: Option<&Path>) -> Result<(), String> {
    if !takes_file(program, std::env::consts::OS) {
        return Err("Open the program yourself: the app cannot do it on this system.".to_string());
    }
    let place = find(program).ok_or("The program is no longer on this computer.")?;
    let output = Command::new("open").arg("-a").arg(place).args(file).output().await.map_err(|e| e.to_string())?;
    if output.status.success() { Ok(()) } else { Err(format!("The program could not be opened. {}", String::from_utf8_lossy(&output.stderr).trim())) }
}

fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join("vpn-files")
}

/// Files that were handed over hold a key, so none may stay.
pub fn clear_files(data_dir: &Path) {
    let folder = folder(data_dir);
    if let Err(e) = std::fs::remove_dir_all(&folder) {
        if e.kind() != std::io::ErrorKind::NotFound {
            eprintln!("{} could not be deleted: {e}", folder.display());
        }
    }
}

/// A place for a file that only this user can enter. It is deleted after ten minutes, and
/// when the app is closed.
pub fn place_for_file(data_dir: &Path, name: &str) -> Result<PathBuf, String> {
    let place = folder(data_dir).join(uuid::Uuid::new_v4().to_string());
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(&place).map_err(|e| format!("{}: {e}", place.display()))?;
    let file = place.join(name);
    let made = SystemTime::now();
    tokio::spawn(async move {
        // The clock, because a sleep does not count the time that the computer sleeps.
        while made.elapsed().is_ok_and(|age| age < KEEP_FILE) {
            tokio::time::sleep(LOOK_AT_CLOCK_EVERY).await;
        }
        let _ = std::fs::remove_dir_all(place);
    });
    Ok(file)
}

/// Remembers whose file it is, so that it can go once that device is connected.
pub fn belongs_to(device_id: &str, file: &Path) {
    if let (Ok(mut files), Some(place)) = (HANDED_OVER.lock(), file.parent()) {
        if let Some(before) = files.insert(device_id.to_string(), place.to_path_buf()) {
            let _ = std::fs::remove_dir_all(before);
        }
    }
}

pub fn clear_file_of(device_id: &str) {
    if let Some(place) = HANDED_OVER.lock().ok().and_then(|mut files| files.remove(device_id)) {
        let _ = std::fs::remove_dir_all(place);
    }
}

/// The address this computer would use to reach the gateway. Nothing is sent.
pub fn own_address(gateway: Ipv4Addr) -> Option<Ipv4Addr> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect((gateway, 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(address) => Some(address),
        _ => None,
    }
}

struct Answered {
    ms: Option<f64>,
}

/// `time=21.3 ms`, or `time<1ms` on Windows. The word is translated there, so it may be missing.
fn read_ms(text: &str) -> Option<f64> {
    let after = text.split("time").nth(1)?.trim_start_matches(['=', '<']);
    after.split(|c: char| !c.is_ascii_digit() && c != '.').next()?.parse().ok()
}

/// `None` = no answer. An error means that it could not be asked.
async fn ping(address: Ipv4Addr) -> Result<Option<Answered>, String> {
    let args: &[&str] = match std::env::consts::OS {
        "windows" => &["-n", "1", "-w", "3000"],
        "macos" => &["-n", "-c", "1", "-t", "3"],
        _ => &["-n", "-c", "1", "-W", "3"],
    };
    let output = quiet("ping").args(args).arg(address.to_string()).output().await.map_err(|e| format!("The program ping could not be started: {e}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    // Windows also calls "destination unreachable" a success, but has no TTL then.
    let answered = output.status.success() && text.to_lowercase().contains("ttl=");
    Ok(answered.then(|| Answered { ms: read_ms(&text) }))
}

/// What this computer sees by itself.
pub async fn look(gateway: &Gateway, device: &Device) -> Result<ConnectionTest, String> {
    let (net, target) = (gateway.net()?, gateway.address()?);
    let address = own_address(target).filter(|address| net.contains(&crate::net::Net { address: *address, bits: 32 })).map(|address| address.to_string());
    let (answer, ping_error) = if address.as_deref() == Some(&device.address) {
        ping(target).await.map_or_else(|e| (None, Some(e)), |answer| (answer, None))
    } else {
        (None, None)
    };
    Ok(ConnectionTest { address, reached: answer.is_some(), ms: answer.and_then(|answer| answer.ms), ping_error, seen: None, gateway_error: None, connected: false })
}

impl ConnectionTest {
    /// Both ends must agree.
    pub fn with_gateway(mut self, device: &Device, answer: Result<Option<Vec<Connected>>, String>) -> Self {
        match answer {
            Ok(list) => self.seen = list.map(|list| list.iter().any(|one| one.device_id == device.id && one.address == device.address)),
            Err(e) => self.gateway_error = Some(e),
        }
        self.connected = self.reached && self.seen == Some(true);
        self
    }
}

#[cfg(test)]
#[path = "../../tests/unit/vpn/client.rs"]
mod tests;
