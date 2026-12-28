//! The files in a SeaweedFS store (photos, uploads), one backup for each bucket. They are read and
//! written through the store itself while it runs: a copy of its disk could be half written, and
//! could not be put back without stopping it. They pass through this app, not the pod's disk.

use super::exec::{TRANSFER, ask};
use super::find::Target;
use crate::error::map_err;
use crate::k8s::http::encode;
use crate::k8s::portforward::{self, ServiceRef};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use hmac::{Hmac, Mac};
use http_body_util::combinators::UnsyncBoxBody;
use http_body_util::{BodyExt, Empty, StreamBody};
use hyper::body::{Bytes, Frame, Incoming};
use hyper::client::conn::http1::SendRequest;
use hyper_util::rt::TokioIo;
use kube::Client;
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};
use std::future::Future;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tokio::sync::mpsc;

/// The program of SeaweedFS. A container that has it can be its filer, or another part of it.
pub(super) const PROGRAM: &str = "weed";
const PAGE: usize = 1000;
const CHUNK: usize = 256 * 1024;
/// Where the store keeps the pieces of uploads that are not finished.
const UNFINISHED: &str = ".uploads";
/// What a browser gets with a file. Its other headers are the store's own.
const HEADERS: [&str; 5] = ["Cache-Control", "Content-Disposition", "Content-Encoding", "Content-Language", "Expires"];
const MIME: &str = "PANEL.mime";
const HEADER: &str = "PANEL.header.";
/// The bit of a folder in the mode of an entry.
const FOLDER: u64 = 1 << 31;

/// The arguments of each running `weed`, and the keys that its filer asks for.
const SETUP: &str = r##"for p in /proc/[0-9]*; do
  first=$(tr '\0' '\n' < "$p/cmdline" 2>/dev/null | head -n 1)
  [ "${first##*/}" = weed ] || continue
  echo '#program'; tr '\0' '\n' < "$p/cmdline"
  for f in "$p/cwd" "$HOME/.seaweedfs" /usr/local/etc/seaweedfs /etc/seaweedfs; do
    [ -r "$f/security.toml" ] && { echo '#settings'; cat "$f/security.toml"; echo; break; }
  done
done
echo '#variables'; env | grep '^WEED_JWT_FILER_SIGNING_'; true"##;

#[derive(Debug, Default, PartialEq)]
struct Filer {
    port: u16,
    write_key: Option<String>,
    read_key: Option<String>,
}

/// The value of `-name=value` or `-name value`; "true" for a flag that stands alone.
fn flag<'a>(args: &[&'a str], name: &str) -> Option<&'a str> {
    args.iter().enumerate().find_map(|(index, arg)| {
        let rest = arg.strip_prefix("--").or_else(|| arg.strip_prefix('-'))?.strip_prefix(name)?;
        match rest.strip_prefix('=') {
            Some(value) => Some(value),
            None if rest.is_empty() => Some(args.get(index + 1).filter(|next| !next.starts_with('-')).copied().unwrap_or("true")),
            None => None,
        }
    })
}

/// The port of the filer that this program runs, if it runs one.
fn filer_port(args: &[&str]) -> Option<u16> {
    let at = args.iter().skip(1).position(|arg| !arg.starts_with('-'))? + 1;
    let (command, args) = (args[at], &args[at + 1..]);
    let on = |name: &str| flag(args, name).is_some_and(|value| value != "false");
    let port = match command {
        "filer" => flag(args, "port"),
        "server" if on("filer") || on("s3") || on("webdav") => flag(args, "filer.port"),
        "mini" => flag(args, "filer.port"),
        _ => return None,
    };
    port.map_or(Some(8888), |port| port.parse().ok())
}

/// `key` of a section of `security.toml`.
fn key_of(settings: &str, section: &str) -> Option<String> {
    let mut inside = false;
    for line in settings.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line.trim_matches(['[', ']']).trim() == section;
        } else if let Some(value) = line.strip_prefix("key").filter(|_| inside).and_then(|rest| rest.trim_start().strip_prefix('=')) {
            let value = value.trim();
            let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            return value[1..].split(quote).next().filter(|key| !key.is_empty()).map(str::to_string);
        }
    }
    None
}

fn parse_setup(output: &str) -> Option<Filer> {
    let (programs, variables) = output.split_once("#variables").unwrap_or((output, ""));
    let (port, settings) = programs.split("#program\n").find_map(|program| {
        let (args, settings) = program.split_once("#settings\n").unwrap_or((program, ""));
        Some((filer_port(&args.lines().collect::<Vec<_>>())?, settings))
    })?;
    let variable = |name: &str| variables.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix('=')).filter(|v| !v.is_empty()).map(str::to_string);
    Some(Filer {
        port,
        write_key: variable("WEED_JWT_FILER_SIGNING_KEY").or_else(|| key_of(settings, "jwt.filer_signing")),
        read_key: variable("WEED_JWT_FILER_SIGNING_READ_KEY").or_else(|| key_of(settings, "jwt.filer_signing.read")),
    })
}

/// A pass for ten minutes, as the filer checks it.
fn pass(key: &str, now: i64) -> Result<String, String> {
    let body = format!("{}.{}", URL_SAFE_NO_PAD.encode(r#"{"alg":"HS256","typ":"JWT"}"#), URL_SAFE_NO_PAD.encode(format!(r#"{{"exp":{}}}"#, now + 600)));
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(key.as_bytes()).map_err(map_err)?;
    mac.update(body.as_bytes());
    Ok(format!("{body}.{}", URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())))
}

fn url(path: &str) -> String {
    path.split('/').map(encode).collect::<Vec<_>>().join("/")
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Entry {
    full_path: String,
    mode: u64,
    #[serde(default)]
    mtime: Option<chrono::DateTime<chrono::Utc>>,
    #[serde(default)]
    mime: String,
    /// Values in base64.
    extended: Option<BTreeMap<String, String>>,
}

impl Entry {
    fn name(&self) -> &str {
        self.full_path.rsplit('/').next().unwrap_or_default()
    }

    fn is_folder(&self) -> bool {
        self.mode & FOLDER != 0
    }

    /// What is kept with the file, to send again when it is put back.
    fn headers(&self) -> Vec<(String, String)> {
        let known = |name: &str| HEADERS.iter().find(|h| h.eq_ignore_ascii_case(name));
        self.extended
            .iter()
            .flatten()
            .filter_map(|(name, value)| Some((known(name)?.to_string(), String::from_utf8(STANDARD.decode(value).ok()?).ok()?)))
            .collect()
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Page {
    entries: Option<Vec<Entry>>,
    #[serde(default)]
    last_file_name: String,
    #[serde(default)]
    should_display_load_more: bool,
}

type Body = UnsyncBoxBody<Bytes, std::io::Error>;

fn nothing() -> Body {
    Empty::new().map_err(|never| match never {}).boxed_unsync()
}

/// One connection to the filer, used for one request after the other.
struct Store {
    client: Client,
    address: ServiceRef,
    filer: Filer,
    sender: Option<SendRequest<Body>>,
}

impl Store {
    /// `None` = this container runs no filer.
    async fn open(client: &Client, target: &Target) -> Result<Option<Self>, String> {
        let Some(filer) = parse_setup(&ask(client, target, SETUP).await?) else { return Ok(None) };
        let address = ServiceRef { namespace: target.namespace.clone(), service: format!("pod/{}", target.pod()), port: filer.port };
        Ok(Some(Self { client: client.clone(), address, filer, sender: None }))
    }

    async fn must(client: &Client, target: &Target) -> Result<Self, String> {
        Self::open(client, target).await?.ok_or_else(|| "The file store does not run in this container any more".to_string())
    }

    async fn sender(&mut self) -> Result<&mut SendRequest<Body>, String> {
        let ready = match &mut self.sender {
            Some(sender) => sender.ready().await.is_ok(),
            None => false,
        };
        if !ready {
            let stream = portforward::open(&self.client, &self.address).await?;
            let (sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await.map_err(map_err)?;
            tokio::spawn(connection);
            self.sender = Some(sender);
        }
        self.sender.as_mut().ok_or_else(|| "No connection".to_string())
    }

    async fn send(&mut self, method: &str, uri: &str, headers: &[(String, String)], body: Body) -> Result<hyper::Response<Incoming>, String> {
        let key = if method == "GET" { &self.filer.read_key } else { &self.filer.write_key };
        let mut request = http::Request::builder().method(method).uri(uri).header(http::header::HOST, "localhost");
        if let Some(key) = key {
            request = request.header(http::header::AUTHORIZATION, format!("Bearer {}", pass(key, chrono::Utc::now().timestamp())?));
        }
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let request = request.body(body).map_err(map_err)?;
        self.sender().await?.send_request(request).await.map_err(|e| format!("The file store: {e}"))
    }

    /// `None` = it is not there.
    async fn get(&mut self, uri: &str) -> Result<Option<hyper::Response<Incoming>>, String> {
        let answer = self.send("GET", uri, &[("Accept".into(), "application/json".into())], nothing()).await?;
        match answer.status().as_u16() {
            200 => Ok(Some(answer)),
            404 => {
                answer.into_body().collect().await.map_err(map_err)?;
                Ok(None)
            }
            status => Err(format!("The file store answered {status} to a read")),
        }
    }

    async fn change(&mut self, method: &str, path: &str, headers: &[(String, String)], body: Body) -> Result<(), String> {
        let answer = self.send(method, &url(path), headers, body).await?;
        let status = answer.status();
        answer.into_body().collect().await.map_err(map_err)?;
        if status.is_success() || (method == "DELETE" && status.as_u16() == 404) {
            return Ok(());
        }
        Err(format!("The file store answered {} for {path}", status.as_u16()))
    }

    async fn folder(&mut self, path: &str) -> Result<Vec<Entry>, String> {
        let mut entries = Vec::new();
        let mut last = String::new();
        loop {
            let uri = format!("{}/?limit={PAGE}&lastFileName={}", url(path), encode(&last));
            let Some(answer) = self.get(&uri).await? else { return Ok(entries) };
            let body = answer.into_body().collect().await.map_err(map_err)?.to_bytes();
            let page: Page = serde_json::from_slice(&body).map_err(|e| format!("The file store lists {path} in an unknown way: {e}"))?;
            let more = page.should_display_load_more && page.last_file_name != last;
            entries.extend(page.entries.unwrap_or_default());
            if !more {
                return Ok(entries);
            }
            last = page.last_file_name;
        }
    }

    /// Every file of a bucket.
    async fn files(&mut self, bucket: &str) -> Result<Vec<Entry>, String> {
        let root = format!("/buckets/{bucket}");
        let (mut files, mut folders) = (Vec::new(), vec![root.clone()]);
        while let Some(folder) = folders.pop() {
            for entry in self.folder(&folder).await? {
                match entry.is_folder() {
                    true if folder == root && entry.name() == UNFINISHED => {}
                    true => folders.push(entry.full_path),
                    false => files.push(entry),
                }
            }
        }
        Ok(files)
    }
}

#[derive(Deserialize)]
struct Rules {
    #[serde(default)]
    locations: Vec<Rule>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rule {
    #[serde(default)]
    location_prefix: String,
    #[serde(default)]
    ttl: String,
}

/// Files that the store deletes by itself within a week are not worth a backup.
fn short_lived(ttl: &str) -> bool {
    let (Some(unit), Ok(count)) = (ttl.chars().last(), ttl.trim_end_matches(|c: char| !c.is_ascii_digit()).parse::<u32>()) else { return false };
    let minutes = match unit {
        'm' => 1,
        'h' => 60,
        'd' => 24 * 60,
        'w' => 7 * 24 * 60,
        _ => return false,
    };
    (1..=7 * 24 * 60).contains(&count.saturating_mul(minutes))
}

/// The buckets to back up, and what is left out.
pub(super) async fn look(client: &Client, target: &Target) -> Result<Option<(Vec<String>, Vec<String>)>, String> {
    tokio::time::timeout(std::time::Duration::from_secs(60), async {
        let Some(mut store) = Store::open(client, target).await? else { return Ok(None) };
        let service = &target.database.service;
        let rules = match store.get("/etc/seaweedfs/filer.conf").await? {
            Some(answer) => serde_json::from_slice::<Rules>(&answer.into_body().collect().await.map_err(map_err)?.to_bytes()).map_err(map_err)?.locations,
            None => Vec::new(),
        };
        let (mut buckets, mut left_out) = (Vec::new(), Vec::new());
        for bucket in store.folder("/buckets").await?.into_iter().filter(|e| e.is_folder() && !e.name().starts_with('.')) {
            let name = bucket.name().to_string();
            if rules.iter().any(|r| r.location_prefix.trim_end_matches('/') == bucket.full_path && short_lived(&r.ttl)) {
                continue;
            }
            if bucket.extended.iter().flatten().any(|(key, _)| key.to_ascii_lowercase().contains("versioning")) {
                left_out.push(format!("{service}: bucket {name} keeps old versions of its files, which is not supported"));
                continue;
            }
            buckets.push(name);
        }
        for other in store.folder("").await?.iter().filter(|e| !matches!(e.name(), "buckets" | "etc" | "topics")) {
            left_out.push(format!("{service}: {} is not in a bucket", other.full_path));
        }
        Ok(Some((buckets, left_out)))
    })
    .await
    .map_err(|_| "The file store did not answer in time".to_string())?
}

async fn in_time<T>(work: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    tokio::time::timeout(TRANSFER, work).await.map_err(|_| "The file store did not answer in time".to_string())?
}

type Archive = tar::Builder<GzEncoder<std::fs::File>>;

/// The start of a file in the archive; its content follows.
fn begin(archive: &mut Archive, name: &str, size: u64, entry: &Entry) -> std::io::Result<()> {
    let headers: Vec<(String, String)> = entry.headers().into_iter().map(|(name, value)| (format!("{HEADER}{name}"), value)).collect();
    let mut kept = vec![("path", name.as_bytes()), (MIME, entry.mime.as_bytes())];
    kept.extend(headers.iter().map(|(name, value)| (name.as_str(), value.as_bytes())));
    archive.append_pax_extensions(kept)?;
    let mut header = tar::Header::new_ustar();
    // The real name is in the lines before: here only 100 bytes fit.
    header.set_path("file")?;
    header.set_mode(0o600);
    header.set_mtime(entry.mtime.map_or(0, |at| at.timestamp().max(0) as u64));
    header.set_size(size);
    header.set_cksum();
    archive.get_mut().write_all(header.as_bytes())
}

/// Writes all files of the bucket to `path`.
pub(super) async fn dump(client: &Client, target: &Target, file: std::fs::File) -> Result<(), String> {
    in_time(async {
        let bucket = &target.database.name;
        let root = format!("/buckets/{bucket}/");
        let mut store = Store::must(client, target).await?;
        let mut archive: Archive = tar::Builder::new(GzEncoder::new(file, Compression::fast()));
        for entry in store.files(bucket).await? {
            let name = entry.full_path.strip_prefix(&root).ok_or("The file store named a file of another bucket")?;
            // Deleted since it was listed.
            let Some(answer) = store.get(&url(&entry.full_path)).await? else { continue };
            let length = answer.headers().get(http::header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
            let length = length.ok_or_else(|| format!("The file store does not say how long {name} is"))?;
            begin(&mut archive, name, length, &entry).map_err(map_err)?;
            let (mut body, mut written) = (answer.into_body(), 0);
            while let Some(frame) = body.frame().await {
                let Ok(data) = frame.map_err(|e| format!("{name}: {e}"))?.into_data() else { continue };
                written += data.len() as u64;
                archive.get_mut().write_all(&data).map_err(map_err)?;
            }
            if written != length {
                return Err(format!("{name} is not complete"));
            }
            archive.get_mut().write_all(&[0; 512][..(512 - length as usize % 512) % 512]).map_err(map_err)?;
        }
        archive.into_inner().and_then(GzEncoder::finish).and_then(|file| file.sync_all()).map_err(map_err)
    })
    .await
}

struct Stored {
    name: String,
    size: u64,
    headers: Vec<(String, String)>,
}

/// Goes through the files of an archive, to its very end: only there it is known to be whole.
fn read_all(path: &Path, mut each: impl FnMut(Stored, &mut dyn Read) -> std::io::Result<()>) -> std::io::Result<()> {
    let bad = |why: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, why.to_string());
    let mut archive = tar::Archive::new(GzDecoder::new(std::io::BufReader::new(std::fs::File::open(path)?)));
    for entry in archive.entries()? {
        let mut entry = entry?;
        let (mut name, mut headers) = (None, Vec::new());
        for line in entry.pax_extensions()?.into_iter().flatten() {
            let line = line?;
            let (key, value) = (line.key().map_err(|e| bad(&e.to_string()))?, line.value().map_err(|e| bad(&e.to_string()))?);
            match key {
                "path" => name = Some(value.to_string()),
                MIME if !value.is_empty() => headers.push(("Content-Type".to_string(), value.to_string())),
                _ => headers.extend(key.strip_prefix(HEADER).map(|header| (header.to_string(), value.to_string()))),
            }
        }
        let name = name.filter(|name| name.split('/').all(|part| !matches!(part, "" | "." | ".."))).ok_or_else(|| bad("The backup has a file without a usable name"))?;
        let stored = Stored { name, size: entry.size(), headers };
        each(stored, &mut entry)?;
    }
    std::io::copy(&mut archive.into_inner(), &mut std::io::sink()).map(|_| ())
}

/// Whether the backup is whole.
pub(super) async fn check(path: PathBuf) -> Result<(), String> {
    tokio::task::spawn_blocking(move || read_all(&path, |_, content| std::io::copy(content, &mut std::io::sink()).map(|_| ())))
        .await
        .map_err(map_err)?
        .map_err(|e| format!("The backup cannot be read: {e}"))
}

/// Puts every file of the backup back, and only then deletes the files that are not in it.
pub(super) async fn restore(client: &Client, target: &Target, path: PathBuf) -> Result<(), String> {
    in_time(async {
        let root = format!("/buckets/{}/", target.database.name);
        let mut store = Store::must(client, target).await?;
        let (files, mut next) = mpsc::channel::<(Stored, mpsc::Receiver<Bytes>)>(1);
        let reading = tokio::task::spawn_blocking(move || {
            read_all(&path, |stored, content| {
                let (chunks, receiver) = mpsc::channel(4);
                if files.blocking_send((stored, receiver)).is_err() {
                    return Err(std::io::Error::other("stopped"));
                }
                let mut buffer = vec![0; CHUNK];
                loop {
                    let count = content.read(&mut buffer)?;
                    if count == 0 || chunks.blocking_send(Bytes::copy_from_slice(&buffer[..count])).is_err() {
                        return Ok(());
                    }
                }
            })
        });
        let mut kept = HashSet::new();
        while let Some((stored, chunks)) = next.recv().await {
            let mut headers = stored.headers;
            headers.push(("Content-Length".into(), stored.size.to_string()));
            let stream = futures::stream::unfold(chunks, |mut chunks| async move { chunks.recv().await.map(|data| (Ok(Frame::data(data)), chunks)) });
            store.change("PUT", &format!("{root}{}", stored.name), &headers, BodyExt::boxed_unsync(StreamBody::new(stream))).await?;
            kept.insert(stored.name);
        }
        reading.await.map_err(map_err)?.map_err(map_err)?;
        for entry in store.files(&target.database.name).await? {
            if !entry.full_path.strip_prefix(&root).is_some_and(|name| kept.contains(name)) {
                store.change("DELETE", &entry.full_path, &[], nothing()).await?;
            }
        }
        Ok(())
    })
    .await
}

#[cfg(test)]
#[path = "../../../tests/unit/backup/cluster/files.rs"]
mod tests;
