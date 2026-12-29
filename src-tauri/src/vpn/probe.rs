//! The test that decides whether a domain is private. It asks for the domain at fixed addresses,
//! so that DNS cannot blur the answer: once from outside, once through the VPN.

use crate::ssh::SshSession;
use crate::vpn::client::own_address;
use crate::vpn::model::Gateway;
use serde::{Deserialize, Serialize};
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

const CONNECT_WITHIN: Duration = Duration::from_secs(6);
const ANSWER_WITHIN: Duration = Duration::from_secs(12);
/// Unlike the other refusals, a firewall or a missing program can be the reason.
/// What the lines of the app answer.
pub const FORBIDDEN: &str = "403 Forbidden";
pub const NOTHING_LISTENS: &str = "Nothing listens there";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Answer {
    /// Any page counts, also a sign-in page or a redirect.
    Answers { status: u16 },
    /// Port 80 only sends the visitor to HTTPS of the same domain.
    OnlyHttps,
    Refuses { why: String },
    /// Not even a connection. A firewall does this, and so does a server that is down.
    Silent,
    /// Nothing can be said, for example without IPv6 here.
    NotKnown { why: String },
}

/// Where a question comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum From {
    Here,
    OtherServer,
    /// The server itself. It passes no firewall, so only a refusal means something.
    ItSelf,
}

/// One public address, asked from outside the VPN.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Outside {
    pub address: IpAddr,
    pub from: From,
    pub https: Answer,
    pub http: Answer,
    /// Another port of the address answered at that moment, so the server is up.
    pub alive: bool,
    /// Ports that lead past the proxy, and that let a visitor in.
    pub open_ports: Vec<u16>,
    /// Open ports of which nobody has said yet whether they lead to the domain.
    pub unsure_ports: Vec<u16>,
    pub paths: Vec<AskedPath>,
}

/// A path besides `/`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AskedPath {
    pub path: String,
    pub https: Answer,
    pub http: Answer,
}

impl Outside {
    /// When nothing could be asked.
    pub fn not_known(address: IpAddr, from: From, why: String) -> Self {
        let answer = Answer::NotKnown { why };
        Self { address, from, https: answer.clone(), http: answer, alive: false, open_ports: Vec::new(), unsure_ports: Vec::new(), paths: Vec::new() }
    }

    fn answers(&self) -> impl Iterator<Item = (String, &Answer)> {
        let at = |port: u16, path: &str| if path == "/" { format!("port {port}") } else { format!("{path}, port {port}") };
        let front = [(at(443, "/"), &self.https), (at(80, "/"), &self.http)];
        front.into_iter().chain(self.paths.iter().flat_map(move |one| [(at(443, &one.path), &one.https), (at(80, &one.path), &one.http)]))
    }

    pub fn says_nothing(&self) -> bool {
        self.answers().all(|(_, answer)| matches!(answer, Answer::Silent | Answer::NotKnown { .. }))
    }

    /// The same change for every answer.
    pub fn map(mut self, other: Option<&Outside>, change: impl Fn(Answer, Option<&Answer>) -> Answer) -> Self {
        self.https = change(self.https, other.map(|other| &other.https));
        self.http = change(self.http, other.map(|other| &other.http));
        for one in &mut self.paths {
            let same = other.and_then(|other| other.paths.iter().find(|other| other.path == one.path));
            one.https = change(one.https.clone(), same.map(|same| &same.https));
            one.http = change(one.http.clone(), same.map(|same| &same.http));
        }
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum Verdict {
    VpnOnly,
    Public,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub verdict: Verdict,
    pub why: String,
    /// Everybody outside is refused. Known also when the inside could not be asked.
    pub closed: bool,
    pub outside: Vec<Outside>,
    /// `None` = this computer is not on the VPN.
    pub inside: Option<Answer>,
}

enum Seen {
    Open(String),
    Closed,
    Unclear(String),
}

fn see(outside: &Outside) -> Seen {
    let address = outside.address;
    if let Some(port) = outside.open_ports.first() {
        return match outside.from {
            From::ItSelf => Seen::Unclear(format!("Port {port} of {address} is open on the server itself. Whether a firewall closes it could not be tested from outside.")),
            _ => Seen::Open(format!("Port {port} of {address} is public and leads past the rule.")),
        };
    }
    let mut unclear = None;
    for (place, answer) in outside.answers() {
        match answer {
            Answer::Answers { status } if outside.from == From::ItSelf => {
                unclear.get_or_insert(format!("{address} answers on {place} with {status}, but only the server itself could be asked."));
            }
            Answer::Answers { status } => return Seen::Open(format!("{address} answers everybody on {place}, with {status}.")),
            Answer::OnlyHttps | Answer::Refuses { .. } => {}
            Answer::Silent if outside.alive => {}
            Answer::Silent => {
                unclear.get_or_insert(format!("{address} does not answer on {place}, and no other port of it does either. The server may be down."));
            }
            Answer::NotKnown { why } => {
                unclear.get_or_insert(format!("{address}, {place}: {why}"));
            }
        }
    }
    if let Some(port) = outside.unsure_ports.first() {
        unclear.get_or_insert(format!("Port {port} of {address} is open, and the app does not know whether it leads to this domain."));
    }
    unclear.map_or(Seen::Closed, Seen::Unclear)
}

/// One open way makes it public. For "VPN only" every way must be closed, and the inside must work.
pub fn decide(outside: Vec<Outside>, inside: Option<Answer>) -> Finding {
    let (mut open, mut unclear) = (None, None);
    for seen in outside.iter().map(see) {
        match seen {
            Seen::Open(why) => open = open.or(Some(why)),
            Seen::Unclear(why) => unclear = unclear.or(Some(why)),
            Seen::Closed => {}
        }
    }
    if outside.is_empty() {
        unclear = Some("No public address could be asked.".to_string());
    }
    let closed = open.is_none() && unclear.is_none();
    let (verdict, why) = match (open, unclear, &inside) {
        (Some(why), _, _) => (Verdict::Public, why),
        (_, Some(why), _) => (Verdict::Unknown, why),
        (_, _, Some(Answer::Answers { .. })) => (Verdict::VpnOnly, "Refused outside, and it answers through the VPN.".to_string()),
        (_, _, Some(Answer::Refuses { .. })) => (Verdict::Unknown, "Refused outside, but also through the VPN. The application itself may refuse, or the rule does not let the VPN in.".to_string()),
        (_, _, Some(_)) => (Verdict::Unknown, "Refused outside, but it does not answer through the VPN.".to_string()),
        (_, _, None) => (Verdict::Unknown, "Refused outside. Connect this computer to the VPN to test the inside.".to_string()),
    };
    Finding { verdict, why, closed, outside, inside }
}

/// Such a question would come from the VPN, and must never count as one from outside.
pub fn is_through_vpn(gateway: &Gateway, target: IpAddr) -> bool {
    let IpAddr::V4(target) = target else { return false };
    let (Ok(net), Some(own)) = (gateway.net(), own_address(target)) else { return false };
    net.contains(&crate::net::Net { address: own, bits: 32 })
}

fn only_https(domain: &str, status: u16, location: &str) -> bool {
    let Some(rest) = (300..400).contains(&status).then(|| location.get(..8).filter(|start| start.eq_ignore_ascii_case("https://")).map(|_| &location[8..])).flatten() else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    host.strip_suffix(":443").unwrap_or(host).eq_ignore_ascii_case(domain)
}

fn read_status(domain: &str, port: u16, status: u16, location: &str) -> Answer {
    match status {
        403 => Answer::Refuses { why: FORBIDDEN.to_string() },
        _ if port == 80 && only_https(domain, status, location) => Answer::OnlyHttps,
        _ => Answer::Answers { status },
    }
}

fn io_kind(error: &reqwest::Error) -> Option<ErrorKind> {
    let mut source: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(error);
    let mut found = None;
    while let Some(inner) = source {
        // Closed without a word, as nginx does with `return 444`.
        if inner.downcast_ref::<hyper::Error>().is_some_and(|e| e.is_incomplete_message()) {
            return Some(ErrorKind::UnexpectedEof);
        }
        // An error can be wrapped in another one of the same type, which `source` steps over.
        let mut io = inner.downcast_ref::<std::io::Error>();
        while let Some(error) = io {
            found = Some(error.kind());
            io = error.get_ref().and_then(|inner| inner.downcast_ref());
        }
        source = inner.source();
    }
    found
}

fn read_error(error: &reqwest::Error) -> Answer {
    if error.is_timeout() {
        // A server that took the connection is not closed, only slow.
        return if error.is_connect() { Answer::Silent } else { Answer::NotKnown { why: "It took the connection, but did not answer in time.".to_string() } };
    }
    match io_kind(error) {
        Some(ErrorKind::ConnectionRefused) => Answer::Refuses { why: NOTHING_LISTENS.to_string() },
        Some(ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::UnexpectedEof | ErrorKind::BrokenPipe) => Answer::Refuses { why: "The connection was closed".to_string() },
        // rustls reports a refused handshake this way.
        Some(ErrorKind::InvalidData) => Answer::Refuses { why: "No HTTPS for this domain".to_string() },
        Some(ErrorKind::TimedOut) => Answer::Silent,
        _ => Answer::NotKnown { why: "It could not be reached from here.".to_string() },
    }
}

/// Asks from this computer. The certificate does not matter here: whoever ignores a warning would
/// see the page too. Nothing secret is sent.
pub async fn ask(domain: &str, address: SocketAddr, https: bool, path: &str) -> Answer {
    let scheme = if https { "https" } else { "http" };
    let client = reqwest::Client::builder()
        .no_proxy()
        .danger_accept_invalid_certs(true)
        .redirect(reqwest::redirect::Policy::none())
        .resolve(domain, address)
        .connect_timeout(CONNECT_WITHIN)
        .timeout(ANSWER_WITHIN)
        .user_agent("deployment-privacy-check")
        .build();
    let client = match client {
        Ok(client) => client,
        Err(e) => return Answer::NotKnown { why: e.to_string() },
    };
    match client.get(format!("{scheme}://{domain}:{}{path}", address.port())).send().await {
        Ok(answer) => {
            let location = answer.headers().get("location").and_then(|value| value.to_str().ok()).unwrap_or_default();
            read_status(domain, if https { 443 } else { 80 }, answer.status().as_u16(), location)
        }
        // The limit for connecting also covers the start of HTTPS, so a slow server looks closed.
        Err(e) => match read_error(&e) {
            Answer::Silent if is_open(address).await => Answer::NotKnown { why: "It took the connection, but did not answer in time.".to_string() },
            answer => answer,
        },
    }
}

pub async fn is_open(address: SocketAddr) -> bool {
    matches!(tokio::time::timeout(CONNECT_WITHIN, tokio::net::TcpStream::connect(address)).await, Ok(Ok(_)))
}

/// `alive_port`: usually SSH, which never goes behind the VPN.
pub async fn outside_from_here(domain: &str, address: IpAddr, alive_port: u16, ports: &[u16], paths: &[String]) -> Outside {
    let at = |port| SocketAddr::new(address, port);
    let open = futures::future::join_all(ports.iter().map(|port| async move { is_open(at(*port)).await.then_some(*port) }));
    let asked = futures::future::join_all(paths.iter().map(|path| async move {
        let (https, http) = tokio::join!(ask(domain, at(443), true, path), ask(domain, at(80), false, path));
        AskedPath { path: path.clone(), https, http }
    }));
    let (https, http, alive, open, paths) = tokio::join!(ask(domain, at(443), true, "/"), ask(domain, at(80), false, "/"), is_open(at(alive_port)), open, asked);
    Outside { address, from: From::Here, https, http, alive, open_ports: open.into_iter().flatten().collect(), unsure_ports: Vec::new(), paths }
}

/// The same questions with `curl`, asked by a server. Changes nothing there.
fn script(domain: &str, address: IpAddr, alive_port: u16, ports: &[u16], paths: &[String]) -> String {
    let quoted = crate::ssh::shell_quote(domain);
    let host = if address.is_ipv6() { format!("[{address}]") } else { address.to_string() };
    let ports: Vec<String> = std::iter::once(alive_port).chain(ports.iter().copied()).map(|port| port.to_string()).collect();
    let all = std::iter::once("/").chain(paths.iter().map(String::as_str)).enumerate();
    let asks: String = all.map(|(at, path)| (at, crate::ssh::shell_quote(path))).map(|(at, path)| format!("ask https 443 {at} {path} & ask http 80 {at} {path} &\n")).collect();
    // Each answer is printed at once: they run side by side, and must not mix.
    format!(
        r#"command -v curl >/dev/null || {{ echo no=curl; exit 0; }}
ask() {{ line=$(curl -skg --noproxy '*' -o /dev/null --connect-timeout 6 -m 12 --resolve {quoted}:$2:{host} -w "$1$3 %{{http_code}} %{{time_connect}} %{{redirect_url}}" "$1://"{quoted}"$4"; echo " exit=$?"); echo "$line"; }}
{asks}for p in {}; do (timeout 6 bash -c "exec 3<>/dev/tcp/{address}/$p" 2>/dev/null && echo "open $p") & done
wait"#,
        ports.join(" ")
    )
}

fn read_curl(domain: &str, port: u16, alive: bool, line: &str) -> Answer {
    let not_known = |why: &str| Answer::NotKnown { why: why.to_string() };
    let Some((rest, exit)) = line.rsplit_once(" exit=") else { return not_known("curl gave no answer.") };
    let mut parts = rest.splitn(4, ' ').skip(1);
    let status: u16 = parts.next().and_then(|text| text.parse().ok()).unwrap_or(0);
    let connected = parts.next().and_then(|text| text.replace(',', ".").parse::<f64>().ok()).is_some_and(|time| time > 0.0);
    let location = parts.next().unwrap_or_default().trim();
    match exit.trim() {
        _ if status > 0 => read_status(domain, port, status, location),
        // Also what curl says without a route to the address.
        "7" if !alive => not_known("The server could not reach it."),
        "7" => Answer::Refuses { why: NOTHING_LISTENS.to_string() },
        "35" | "52" | "56" => Answer::Refuses { why: "The connection was closed".to_string() },
        "28" if !connected => Answer::Silent,
        "28" => not_known("It took the connection, but did not answer in time."),
        _ => not_known("The server could not reach it."),
    }
}

fn read_script(text: &str, domain: &str, address: IpAddr, from: From, alive_port: u16, paths: &[String]) -> Outside {
    let line = |start: &str| text.lines().find(|line| line.starts_with(start));
    let open: Vec<u16> = text.lines().filter_map(|line| line.strip_prefix("open ")?.trim().parse().ok()).collect();
    let alive = open.contains(&alive_port);
    let answer = |scheme: &str, port, at: usize| match line(&format!("{scheme}{at} ")) {
        Some(line) => read_curl(domain, port, alive, line),
        None => Answer::NotKnown { why: if line("no=curl").is_some() { "The server that asks has no curl." } else { "The server gave no answer." }.to_string() },
    };
    Outside {
        address,
        from,
        https: answer("https", 443, 0),
        http: answer("http", 80, 0),
        alive,
        open_ports: open.into_iter().filter(|port| *port != alive_port).collect(),
        unsure_ports: Vec::new(),
        paths: paths.iter().enumerate().map(|(at, path)| AskedPath { path: path.clone(), https: answer("https", 443, at + 1), http: answer("http", 80, at + 1) }).collect(),
    }
}

/// For an address that this computer reaches only through the VPN, or not at all. Also to compare:
/// a network can answer in place of a server.
pub async fn outside_from_server(session: &SshSession, domain: &str, address: IpAddr, from: From, alive_port: u16, ports: &[u16], paths: &[String]) -> Outside {
    match session.execute_full(&script(domain, address, alive_port, ports, paths)).await {
        Ok(output) => read_script(&output.stdout, domain, address, from, alive_port, paths),
        Err(e) => Outside::not_known(address, from, format!("The server that asks did not answer: {e}")),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/vpn/probe.rs"]
mod tests;
