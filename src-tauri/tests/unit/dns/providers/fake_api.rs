use serde_json::Value;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// An answer with this field has its number as the HTTP status, instead of 200.
pub const STATUS: &str = "fake_status";

pub type Asked = Arc<Mutex<Vec<(String, Value)>>>;

/// Answers on this computer in place of a provider. Keeps every request that changes something,
/// as `METHOD /path` with its body. A body that is not JSON (a form) is part of the line.
/// A text is answered as it is, anything else as JSON.
pub async fn serve(answer: fn(&str) -> Value) -> (String, Asked) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let asked = Asked::default();
    let kept = asked.clone();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut text = String::new();
            let mut part = [0; 4096];
            let (head, body) = loop {
                let read = socket.read(&mut part).await.unwrap();
                text.push_str(&String::from_utf8_lossy(&part[..read]));
                let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                let length = head.lines().find_map(|line| line.to_lowercase().strip_prefix("content-length: ")?.parse::<usize>().ok());
                if body.len() >= length.unwrap_or(0) {
                    break (head.to_string(), body.to_string());
                }
            };
            let line = head.lines().next().unwrap().trim_end_matches(" HTTP/1.1").to_string();
            let json = serde_json::from_str(&body).ok();
            let line = if json.is_none() && !body.is_empty() { format!("{line} {body}") } else { line };
            let answer = answer(&line);
            let status = answer.get(STATUS).and_then(Value::as_u64).unwrap_or(200);
            let reply = match answer {
                Value::String(text) => text,
                other => other.to_string(),
            };
            if !line.starts_with("GET") {
                kept.lock().unwrap().push((line, json.unwrap_or(Value::Null)));
            }
            let reply = format!("HTTP/1.1 {status} OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len());
            socket.write_all(reply.as_bytes()).await.unwrap();
        }
    });
    (base, asked)
}
