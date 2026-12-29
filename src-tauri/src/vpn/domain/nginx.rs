//! The rule in the configuration of an nginx that is installed on the server itself. No deploy
//! writes over it there, so the app may change it.

use crate::server::model::Server;
use crate::server::root::RootShell;
use crate::ssh::shell_quote;
use crate::vpn::domain::rule::{Change, RulePlan};
use base64::Engine;
use std::ops::Range;
use std::time::Duration;

const BEGIN: &str = "# Only the VPN, added by Deployment Manager";
const END: &str = "# End of: only the VPN";
const FOLDER: &str = "/var/lib/deployment-app/nginx";
const LOOK_WITHIN: Duration = Duration::from_secs(40);
const CHANGE_WITHIN: Duration = Duration::from_secs(90);

struct Block {
    names: Vec<String>,
    /// Behind the last `server_name …;`.
    after_name: usize,
    body: Range<usize>,
    /// It decides about addresses itself, somewhere inside.
    has_own_rule: bool,
    /// Files that it takes in, as written.
    includes: Vec<String>,
}

/// All `server` blocks. An error when the file has something that this does not understand.
fn blocks(text: &str) -> Result<Vec<Block>, String> {
    if text.contains("_by_lua_block") {
        return Err("It has Lua code, which the app does not read.".to_string());
    }
    let (mut found, mut open) = (Vec::new(), Vec::<Option<Block>>::new());
    let (mut words, mut word) = (Vec::<String>::new(), String::new());
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            '#' if word.is_empty() => while chars.next_if(|(_, c)| *c != '\n').is_some() {},
            '"' | '\'' if word.is_empty() => loop {
                match chars.next() {
                    None => return Err("A quote in it does not end.".to_string()),
                    Some((_, '\\')) => word.extend(chars.next().map(|(_, c)| c)),
                    Some((_, end)) if end == c => break,
                    Some((_, c)) => word.push(c),
                }
            },
            '\\' => {
                word.push(c);
                word.extend(chars.next().map(|(_, c)| c));
            }
            // `${name}` is a variable, not a block.
            '{' if word.ends_with('$') => {
                word.push(c);
                while let Some((_, c)) = chars.next_if(|(_, c)| *c != '}') {
                    word.push(c);
                }
                word.extend(chars.next().map(|(_, c)| c));
            }
            c if c.is_whitespace() || matches!(c, ';' | '{' | '}') => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                match c {
                    ';' => {
                        if let (Some("server_name"), Some(Some(block))) = (words.first().map(String::as_str), open.last_mut()) {
                            block.names.extend(words.drain(1..));
                            block.after_name = at + 1;
                        }
                        if matches!(words.first().map(String::as_str), Some("allow" | "deny" | "satisfy")) {
                            open.iter_mut().flatten().for_each(|block| block.has_own_rule = true);
                        }
                        if let [name, file] = &words[..] {
                            if name == "include" {
                                open.iter_mut().flatten().for_each(|block| block.includes.push(file.clone()));
                            }
                        }
                        words.clear();
                    }
                    '{' => {
                        let is_server = words.len() == 1 && words[0] == "server";
                        open.push(is_server.then(|| Block { names: Vec::new(), after_name: at + 1, body: at + 1..at + 1, has_own_rule: false, includes: Vec::new() }));
                        words.clear();
                    }
                    '}' => {
                        let Some(closed) = open.pop() else { return Err("It closes a block that is not open.".to_string()) };
                        found.extend(closed.map(|block| Block { body: block.body.start..at, ..block }));
                        words.clear();
                    }
                    _ => {}
                }
            }
            c => word.push(c),
        }
    }
    if open.is_empty() { Ok(found) } else { Err("A block in it does not end.".to_string()) }
}

fn of_domain(text: &str, domain: &str) -> Result<Vec<Block>, String> {
    Ok(blocks(text)?.into_iter().filter(|block| block.names.iter().any(|name| name.eq_ignore_ascii_case(domain))).collect())
}

fn is_ours(text: &str, block: &Block) -> bool {
    text[block.body.clone()].contains(BEGIN)
}

#[derive(Debug, Default, PartialEq)]
struct Edit {
    text: String,
    changed: usize,
    /// Blocks that have the lines already.
    ready: usize,
    /// Blocks with our lines, but for another range.
    foreign: usize,
    /// Lines that were taken away.
    gone: Vec<String>,
    /// Other domains in the same blocks.
    also: Vec<String>,
}

/// `decides`: whether a file that a block takes in has rules about addresses.
fn add(text: &str, domain: &str, range: &str, decides: &dyn Fn(&str) -> bool) -> Result<Edit, String> {
    let mut edit = Edit { text: text.to_string(), ..Default::default() };
    // From the end, so that the places before stay right.
    for block in of_domain(text, domain)?.iter().rev() {
        if is_ours(text, block) {
            if !text[block.body.clone()].contains(&format!("allow {range};")) {
                edit.foreign += 1;
            } else {
                edit.ready += 1;
            }
            continue;
        }
        if block.has_own_rule {
            return Err("It already has allow, deny or satisfy for this domain. Only you can say how they go together.".to_string());
        }
        if let Some(file) = block.includes.iter().find(|file| decides(file)) {
            return Err(format!("It takes in {file}, which has allow, deny or satisfy. Only you can say how they go together."));
        }
        let line = text[..block.after_name].rfind('\n').map_or(0, |at| at + 1);
        let indent: String = text[line..].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let rest = text[block.after_name..].lines().next().unwrap_or_default();
        // What follows on the same line would become a part of our comment.
        let next = if rest.trim().is_empty() { String::new() } else { format!("\n{indent}") };
        edit.text.insert_str(block.after_name, &format!("\n{indent}{BEGIN}\n{indent}allow {range};\n{indent}deny all;\n{indent}{END}{next}"));
        edit.changed += 1;
        edit.also.extend(block.names.iter().filter(|name| !name.eq_ignore_ascii_case(domain)).cloned());
    }
    edit.also.sort();
    edit.also.dedup();
    Ok(edit)
}

fn take_away(text: &str, domain: &str) -> Result<Edit, String> {
    let mut edit = Edit { text: text.to_string(), ..Default::default() };
    for block in of_domain(text, domain)?.iter().rev().filter(|block| is_ours(text, block)) {
        let body = &text[block.body.clone()];
        let (Some(begin), Some(end)) = (body.find(BEGIN), body.find(END)) else { return Err("The lines of the app were changed by hand.".to_string()) };
        let begin = body[..begin].rfind('\n').unwrap_or(begin);
        // Only our own lines, and nothing that somebody put between them.
        let ours = begin < end && body[begin..end].lines().map(str::trim).all(|line| line.is_empty() || line == BEGIN || line == "deny all;" || (line.starts_with("allow ") && line.ends_with(';')));
        if !ours {
            return Err("The lines of the app were changed by hand.".to_string());
        }
        edit.gone.extend(body[begin..end].lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')).map(String::from));
        edit.text.replace_range(block.body.start + begin..block.body.start + end + END.len(), "");
        edit.changed += 1;
    }
    Ok(edit)
}

#[derive(Debug, Clone, PartialEq)]
struct File {
    /// Without links.
    path: String,
    /// As nginx knows it.
    loaded_as: String,
    sha: String,
    text: String,
}

/// Whether nginx means this file: `*` stands for anything but a `/`.
fn matches(pattern: &str, path: &str) -> bool {
    matches_bytes(pattern.as_bytes(), path.as_bytes())
}

fn matches_bytes(pattern: &[u8], path: &[u8]) -> bool {
    match (pattern.first(), path.first()) {
        (None, None) => true,
        (Some(b'*'), _) => matches_bytes(&pattern[1..], path) || path.first().is_some_and(|c| *c != b'/') && matches_bytes(pattern, &path[1..]),
        (Some(b'?'), Some(c)) => *c != b'/' && matches_bytes(&pattern[1..], &path[1..]),
        (Some(p), Some(c)) => p == c && matches_bytes(&pattern[1..], &path[1..]),
        _ => false,
    }
}

/// Files with rules about addresses, also through files that they take in themselves.
fn decides(files: &[File], pattern: &str, depth: u8) -> bool {
    let pattern = if pattern.starts_with('/') { pattern.to_string() } else { format!("/etc/nginx/{pattern}") };
    // `[ab]` is rare here. Rather ask the person than guess.
    if depth == 0 || pattern.contains('[') {
        return true;
    }
    files.iter().filter(|file| matches(&pattern, &file.loaded_as)).any(|file| {
        // Read as the inside of a block. What cannot be read may have a rule.
        blocks(&format!("server {{\n{}\n}}", file.text)).map_or(true, |all| all.iter().any(|block| block.has_own_rule || block.includes.iter().any(|next| decides(files, next, depth - 1))))
    })
}

/// All files that nginx has loaded.
const LOOK: &str = r#"command -v nginx >/dev/null && systemctl is-active --quiet nginx || { echo none; exit 0; }
nginx -T >/dev/null 2>&1 || { nginx -t 2>&1 | tail -n 3; exit 1; }
nginx -T 2>/dev/null | sed -n 's/^# configuration file \(.*\):$/\1/p' | sort -u | while read -r f; do
  echo "file=$(sha256sum < "$f" | cut -c1-64) $(base64 -w0 < "$f") $(printf %s "$f" | base64 -w0) $(readlink -f "$f")"
done
echo end"#;

fn read_files(text: &str) -> Result<Vec<File>, String> {
    if text.lines().any(|line| line == "none") {
        return Err("The app writes the rule only for an nginx that is installed on the server itself, and none runs there. Add the lines to your project.".to_string());
    }
    if !text.lines().any(|line| line == "end") {
        return Err("The server did not answer completely. Try again.".to_string());
    }
    let mut files = Vec::new();
    for line in text.lines().filter_map(|line| line.strip_prefix("file=")) {
        let [sha, content, loaded_as, path] = line.splitn(4, ' ').collect::<Vec<_>>()[..] else { return Err("The server gave a file that cannot be read.".to_string()) };
        // `plan_files` refuses to write a file in which something was replaced here.
        let read = |text: &str| base64::engine::general_purpose::STANDARD.decode(text).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).ok_or_else(|| format!("{path} could not be read"));
        files.push(File { path: path.to_string(), loaded_as: read(loaded_as)?, sha: sha.to_string(), text: read(content)? });
    }
    Ok(files)
}

/// It can run again after it was cut off anywhere: the earlier files are kept until nginx has
/// taken the new ones, and a file is replaced as a whole.
fn change_script(files: &[(File, String)]) -> String {
    let each = |line: &dyn Fn(usize, &File, &str) -> String| files.iter().enumerate().map(|(at, (file, _))| line(at, file, &shell_quote(&file.path))).collect::<String>();
    let new: String = files.iter().enumerate().map(|(at, (_, text))| format!("base64 -d > {FOLDER}/new.{at} <<'FILE_END' || exit 1\n{}\nFILE_END\n", base64::engine::general_purpose::STANDARD.encode(text))).collect();
    format!(
        r#"put() {{
  t="$(dirname "$2")/.$(basename "$2").deployment"
  cp -p "$2" "$t" && cat "$1" > "$t" && mv "$t" "$2" || {{ rm -f "$t"; return 1; }}
}}
undo() {{
  for p in {FOLDER}/path.*; do
    put {FOLDER}/old."${{p##*.}}" "$(cat "$p")" || fail 'The earlier files could not be put back. They are in {FOLDER}: old.0 belongs to the file that path.0 names.'
  done
  rm -f {FOLDER}/unfinished
}}
# An earlier change was cut off.
[ ! -e {FOLDER}/unfinished ] || undo
rm -f {FOLDER}/new.* {FOLDER}/old.* {FOLDER}/path.*
{new}same=yes
{}if [ $same = yes ]; then
  nginx -t >/dev/null 2>&1 && systemctl reload nginx || fail 'The files are written, but nginx did not take them.'
  exit 0
fi
{}nginx -t >/dev/null 2>&1 || fail 'nginx reports an error in its settings already. Nothing was changed.'
{}: > {FOLDER}/unfinished || exit 1
{}if ! nginx -t > {FOLDER}/said 2>&1; then undo; tail -n 3 {FOLDER}/said; fail 'nginx refuses the change. The earlier files are back, and it was not reloaded.'; fi
if ! systemctl reload nginx; then undo; systemctl reload nginx; fail 'nginx did not reload. The earlier files are back.'; fi
rm -f {FOLDER}/unfinished
rm -f {FOLDER}/new.* {FOLDER}/old.* {FOLDER}/path.* {FOLDER}/said"#,
        each(&|at, _, path| format!("cmp -s {FOLDER}/new.{at} {path} || same=\n")),
        each(&|_, file, path| format!("[ \"$(sha256sum < {path} | cut -c1-64)\" = {} ] || fail 'A file changed since you looked. Nothing was changed.'\n", file.sha)),
        each(&|at, _, path| format!("cp -p {path} {FOLDER}/old.{at} && printf %s {path} > {FOLDER}/path.{at} || exit 1\n")),
        each(&|at, _, path| format!("put {FOLDER}/new.{at} {path} || {{ undo; fail 'A file could not be written. The earlier ones are back.'; }}\n")),
    )
}

pub struct Planned {
    pub plan: RulePlan,
    files: Vec<(File, String)>,
}

#[cfg(test)]
impl Planned {
    pub fn with_text(mut self, text: &str) -> Self {
        self.files[0].1 = text.to_string();
        self
    }
}

fn plan_files(files: Vec<File>, domain: &str, range: &str) -> Result<Planned, String> {
    let in_file = |file: &File, e: String| format!("{}: {e} Change it by hand.", file.path);
    let mut added = Vec::new();
    let names_it = |file: &&File| file.text.to_lowercase().contains(&domain.to_lowercase());
    for file in files.iter().filter(names_it) {
        added.push((file, add(&file.text, domain, range, &|include| decides(&files, include, 5)).map_err(|e| in_file(file, e))?));
    }
    // The same file can be loaded under two names.
    added.sort_by(|one, other| one.0.path.cmp(&other.0.path));
    added.dedup_by(|one, other| one.0.path == other.0.path);
    let count = |of: &dyn Fn(&Edit) -> usize| added.iter().map(|(_, edit)| of(edit)).sum::<usize>();
    let (changed, ready, foreign) = (count(&|edit| edit.changed), count(&|edit| edit.ready), count(&|edit| edit.foreign));
    if changed + ready + foreign == 0 {
        return Err(format!("No server block of nginx has the name {domain}. Add the lines by hand."));
    }
    // Those of an earlier gateway go away first.
    let on = changed == 0 || foreign > 0;
    let mut also: Vec<String> = added.iter().flat_map(|(_, edit)| edit.also.clone()).collect();
    also.sort();
    also.dedup();
    let (mut changes, mut files) = (Vec::new(), Vec::new());
    for (file, edit) in added {
        let edit = if on { take_away(&file.text, domain).map_err(|e| in_file(file, e))? } else { edit };
        if edit.changed == 0 {
            continue;
        }
        if file.text.contains(char::REPLACEMENT_CHARACTER) {
            return Err(in_file(file, "It is not plain UTF-8 text.".to_string()));
        }
        if !file.path.starts_with("/etc/nginx/") {
            return Err(format!("{} is not in /etc/nginx, so a project may write it. Add the lines there.", file.path));
        }
        let place = format!("{}, in {}", file.path, if edit.changed == 1 { "the server block".to_string() } else { format!("{} server blocks", edit.changed) });
        changes.push(if on { Change { place, before: edit.gone.join("\n"), after: String::new() } } else { Change { place, before: String::new(), after: format!("allow {range};\ndeny all;") } });
        files.push((file.clone(), edit.text));
    }
    let mut notes = Vec::new();
    if !also.is_empty() {
        notes.push(format!("The same block serves {}. The rule closes that too.", also.join(", ")));
    }
    if foreign > 0 {
        notes.push("These lines are for another gateway, so they refuse the devices of this one. Take them away, then look again and write the new rule.".to_string());
    }
    Ok(Planned { plan: RulePlan { on, changes, notes }, files })
}

fn shell(server: &Server) -> RootShell {
    RootShell::new(server.clone(), "deployment-nginx-step", FOLDER)
}

pub async fn plan(server: &Server, domain: &str, range: &str) -> Result<Planned, String> {
    let output = shell(server).once(LOOK, LOOK_WITHIN).await?;
    if output.status != "0" {
        return Err(format!("nginx reports an error in its settings: {}", output.text));
    }
    plan_files(read_files(&output.text)?, domain, range)
}

pub async fn change(server: &Server, planned: &Planned) -> Result<(), String> {
    shell(server).step(&change_script(&planned.files), CHANGE_WITHIN).await
}

#[cfg(test)]
#[path = "../../../tests/unit/vpn/domain/nginx.rs"]
mod tests;
