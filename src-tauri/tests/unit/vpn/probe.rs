use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PAGE: Answer = Answer::Answers { status: 200 };

fn refused() -> Answer {
    Answer::Refuses { why: "403 Forbidden".into() }
}

fn outside(https: Answer, http: Answer) -> Outside {
    Outside { address: "203.0.113.24".parse().unwrap(), from: From::Here, https, http, alive: true, open_ports: Vec::new(), unsure_ports: Vec::new(), paths: Vec::new() }
}

fn verdict(outside: Outside, inside: Option<Answer>) -> Verdict {
    decide(vec![outside], inside).verdict
}

#[test]
fn vpn_only_needs_a_refusal_outside_and_a_page_inside() {
    for http in [refused(), Answer::OnlyHttps, Answer::Silent] {
        assert_eq!(verdict(outside(refused(), http), Some(PAGE)), Verdict::VpnOnly);
    }
    assert_eq!(verdict(outside(refused(), refused()), Some(Answer::Answers { status: 401 })), Verdict::VpnOnly);
}

#[test]
fn any_page_outside_is_public() {
    for status in [200, 302, 401, 404, 500] {
        assert_eq!(verdict(outside(Answer::Answers { status }, refused()), Some(PAGE)), Verdict::Public);
        assert_eq!(verdict(outside(refused(), Answer::Answers { status }), None), Verdict::Public);
    }
    // One address of several is enough, also after one that is not clear.
    let unclear = outside(Answer::NotKnown { why: "no IPv6".into() }, refused());
    assert_eq!(decide(vec![unclear, outside(PAGE, refused())], Some(PAGE)).verdict, Verdict::Public);
}

#[test]
fn a_port_that_leads_past_the_rule_is_public() {
    let open = Outside { open_ports: vec![5432], ..outside(refused(), refused()) };
    let found = decide(vec![open.clone()], Some(PAGE));
    assert!(found.verdict == Verdict::Public && found.why.contains("5432"));
    assert_eq!(verdict(Outside { from: From::ItSelf, ..open }, Some(PAGE)), Verdict::Unknown);
}

#[test]
fn a_single_open_path_is_public_on_both_ports() {
    let path = |https, http| Outside { paths: vec![AskedPath { path: "/health".into(), https, http }], ..outside(refused(), Answer::OnlyHttps) };
    for open in [path(PAGE, refused()), path(refused(), PAGE)] {
        let found = decide(vec![open], Some(PAGE));
        assert!(found.verdict == Verdict::Public && found.why.contains("/health"), "{found:?}");
    }
    assert_eq!(verdict(path(refused(), Answer::OnlyHttps), Some(PAGE)), Verdict::VpnOnly);
    assert_eq!(verdict(path(Answer::NotKnown { why: String::new() }, refused()), Some(PAGE)), Verdict::Unknown);
}

#[test]
fn a_port_that_nobody_explained_is_not_private() {
    let found = decide(vec![Outside { unsure_ports: vec![9000], ..outside(refused(), refused()) }], Some(PAGE));
    assert!(found.verdict == Verdict::Unknown && !found.closed && found.why.contains("9000"));
}

#[test]
fn everything_else_is_unknown() {
    assert_eq!(verdict(outside(refused(), refused()), Some(refused())), Verdict::Unknown);
    assert_eq!(verdict(outside(refused(), refused()), Some(Answer::Silent)), Verdict::Unknown);
    assert_eq!(verdict(Outside { alive: false, ..outside(Answer::Silent, Answer::Silent) }, Some(PAGE)), Verdict::Unknown);
    assert_eq!(verdict(outside(Answer::NotKnown { why: String::new() }, refused()), Some(PAGE)), Verdict::Unknown);
    let none = decide(Vec::new(), Some(PAGE));
    assert!(none.verdict == Verdict::Unknown && !none.closed);
    let not_connected = decide(vec![outside(refused(), refused())], None);
    assert!(not_connected.verdict == Verdict::Unknown && not_connected.closed);
}

#[test]
fn the_server_itself_can_only_prove_a_refusal() {
    let own = |https| Outside { from: From::ItSelf, ..outside(https, refused()) };
    assert_eq!(verdict(own(PAGE), Some(PAGE)), Verdict::Unknown);
    assert_eq!(verdict(own(refused()), Some(PAGE)), Verdict::VpnOnly);
}

#[test]
fn only_the_way_to_https_of_the_same_domain_is_no_page() {
    let read = |location| read_status("a.example.com", 80, 301, location);
    assert_eq!(read("https://a.example.com/x"), Answer::OnlyHttps);
    assert_eq!(read("HTTPS://A.example.com:443"), Answer::OnlyHttps);
    for other in ["https://a.example.com.evil.example/", "https://b.example.com/", "http://a.example.com/", "/login", "", "https://", "ünïcödé"] {
        assert_eq!(read(other), Answer::Answers { status: 301 }, "{other}");
    }
    assert_eq!(read_status("a.example.com", 443, 301, "https://a.example.com/x"), Answer::Answers { status: 301 });
}

#[test]
fn answers_of_curl() {
    let address: IpAddr = "2001:db8::1".parse().unwrap();
    let paths = ["/health".to_string()];
    let read = |text: &str| read_script(text, "a.example.com", address, From::OtherServer, 22, &paths);
    let found = read("open 22\nhttp0 301 0.01 https://a.example.com/ exit=0\nhttps0 403 0.02  exit=0\nopen 8080\nhttp1 200 0.1  exit=0\nhttps1 403 0.1  exit=0\n");
    assert_eq!((found.https, found.http, found.alive, found.open_ports), (refused(), Answer::OnlyHttps, true, vec![8080]));
    assert_eq!(found.paths, [AskedPath { path: "/health".into(), https: refused(), http: PAGE }]);
    let found = read("https0 000 0,000000  exit=28\nhttp0 000 0.4  exit=28\n");
    assert_eq!(found.https, Answer::Silent);
    assert!(matches!(found.http, Answer::NotKnown { .. }) && !found.alive);
    let found = read("open 22\nhttps0 000 0.1  exit=35\nhttp0 000 0  exit=7\n");
    assert!(matches!(found.https, Answer::Refuses { .. }) && matches!(found.http, Answer::Refuses { .. }));
    // Without a route to the address, curl says 7 as well.
    for text in ["", "no=curl\n", "https0 000 0  exit=7\n", "https0 000 0  exit=45\nhttp0 000 0  exit=6\n"] {
        assert!(matches!(read(text).https, Answer::NotKnown { .. }), "{text}");
    }
}

#[cfg(unix)]
#[test]
fn the_script_is_valid_with_any_path() {
    let paths = ["/a'b".to_string(), "/x?a=[1]&b={2}".to_string(), "/$(id)`id`\"".to_string()];
    let script = script("a.example.com", "2001:db8::1".parse().unwrap(), 22, &[80], &paths);
    let output = std::process::Command::new("sh").args(["-n", "-c", &script]).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(script.contains("'/$(id)`id`\"'"));
}

/// Answers one connection with these bytes, then closes it.
async fn server(bytes: &'static str) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let _ = stream.read(&mut [0; 4096]).await;
        let _ = stream.write_all(bytes.as_bytes()).await;
    });
    address
}

#[tokio::test]
async fn asks_at_the_given_address() {
    let http = |bytes| async move { ask("a.example.com", server(bytes).await, false, "/").await };
    assert_eq!(http("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n").await, PAGE);
    assert_eq!(http("HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n").await, refused());
    // Followed, it would ask somebody else.
    assert_eq!(http("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/\r\nContent-Length: 0\r\n\r\n").await, Answer::Answers { status: 302 });
    assert!(matches!(http("").await, Answer::Refuses { .. }));
    // Not HTTPS at all, a refused handshake, and a closed connection.
    for bytes in ["HTTP/1.1 400 Bad Request\r\n\r\n", "\x15\x03\x03\0\x02\x02\x70", ""] {
        let answer = ask("a.example.com", server(bytes).await, true, "/").await;
        assert!(matches!(answer, Answer::Refuses { .. }), "{bytes:?} {answer:?}");
    }
    let nobody = { tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap() };
    assert_eq!(ask("a.example.com", nobody, true, "/").await, Answer::Refuses { why: "Nothing listens there".into() });
    assert!(!is_open(nobody).await);
}

/// The time limit for connecting includes the start of HTTPS.
#[tokio::test]
async fn a_server_that_takes_the_connection_and_is_stuck_is_not_closed() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let answer = ask("a.example.com", listener.local_addr().unwrap(), true, "/").await;
    assert!(matches!(answer, Answer::NotKnown { .. }), "{answer:?}");
}
