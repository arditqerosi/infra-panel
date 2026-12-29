//! Takes out of a package's settings what looks like a password. It goes by the name of a setting
//! and by the form of its value, and rather hides too much: a password in plain sight cannot be
//! taken back.

use serde_json::Value;

pub const HIDDEN: &str = "(hidden)";

const SECRET_WORDS: [&str; 13] = [
    "pass", "pwd", "secret", "token", "credential", "apikey", "privatekey", "accesskey", "connectionstring", "dsn", "webhook", "cookie", "authorization",
];
/// These name a Secret of the cluster, not what is in it.
const REFERENCES: [&str; 5] = ["existingsecret", "secretname", "secretref", "secretkeyref", "imagepullsecrets"];
const SECRET_STARTS: [&str; 10] = ["ghp_", "gho_", "github_pat_", "glpat-", "xox", "sk_live_", "sk-", "AKIA", "eyJ", "AGE-SECRET-KEY-"];

/// `api-key`, `API_KEY` and `apiKey` are the same word.
fn plain(name: &str) -> String {
    name.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase()
}

fn is_reference(name: &str) -> bool {
    let name = plain(name);
    REFERENCES.iter().any(|word| name.ends_with(word))
}

fn is_secret_name(name: &str) -> bool {
    let name = plain(name);
    !is_reference(&name) && (SECRET_WORDS.iter().any(|word| name.contains(word)) || (name.ends_with("key") && name != "topologykey"))
}

/// `postgres://user:password@host`
fn has_login(text: &str) -> bool {
    text.split("://").skip(1).any(|rest| {
        let host = rest.split(['/', '?', '#', ' ', '\n', '"', '\'']).next().unwrap_or_default();
        // A password may hold a slash, so the part before the `@` is looked at as well.
        host.contains('@') || rest.split_whitespace().next().is_some_and(|word| word.split_once('@').is_some_and(|(login, _)| login.contains(':')))
    })
}

/// `password=…`, `--token …` or `apiKey: …` inside a longer text, such as a configuration file.
fn assigns_secret(text: &str) -> bool {
    text.lines().any(|line| {
        let named = line.split([':', '=']).collect::<Vec<_>>();
        let assigned = named.windows(2).any(|pair| {
            let name = pair[0].trim_end_matches(['"', '\'', ' ']);
            let name = name.rsplit([' ', ',', '{', '"', '\'', ';', '&', '?']).next().unwrap_or_default();
            is_secret_name(name) && !pair[1].trim().is_empty()
        });
        let words = line.split_whitespace().collect::<Vec<_>>();
        assigned || words.windows(2).any(|pair| pair[0].starts_with('-') && !pair[0].contains('=') && is_secret_name(pair[0]))
    })
}

/// A long run of mixed characters. A checksum of an image is one too, but is named as such.
fn looks_random(text: &str) -> bool {
    let text = text.trim();
    let has = |test: fn(&char) -> bool| text.chars().any(|c| test(&c));
    if text.len() < 24 || !text.chars().all(|c| c.is_ascii_alphanumeric() || "+/=_-".contains(c)) || !has(char::is_ascii_digit) {
        return false;
    }
    let mixed = has(char::is_ascii_uppercase) && has(char::is_ascii_lowercase);
    mixed || (text.len() >= 32 && text.chars().all(|c| c.is_ascii_hexdigit()))
}

fn is_secret_text(text: &str) -> bool {
    let starts = |word: &str| SECRET_STARTS.iter().any(|start| word.starts_with(start));
    text.contains("-----BEGIN")
        || text.contains("Bearer ")
        || text.contains("Basic ")
        || has_login(text)
        || assigns_secret(text)
        || text.split(|c: char| c.is_whitespace() || "\"'=:,".contains(c)).any(starts)
        || looks_random(text)
}

pub fn text(text: String) -> String {
    if is_secret_text(&text) {
        HIDDEN.to_string()
    } else {
        text
    }
}

/// The settings, and how many values were hidden.
pub fn settings(mut value: Value) -> (Value, usize) {
    let mut hidden = 0;
    hide(&mut value, false, &mut hidden);
    (value, hidden)
}

/// What was hidden, to take it out of other texts too. A short one would hide half of a log.
pub fn values(value: &Value) -> Vec<String> {
    fn walk(before: &Value, after: &Value, found: &mut Vec<String>) {
        match (before, after) {
            (Value::Object(before), Value::Object(after)) => before.iter().filter_map(|(name, one)| Some((one, after.get(name)?))).for_each(|(one, other)| walk(one, other, found)),
            (Value::Array(before), Value::Array(after)) => before.iter().zip(after).for_each(|(one, other)| walk(one, other, found)),
            (Value::String(text), after) if text != after => found.push(text.clone()),
            (Value::Number(number), after) if before != after => found.push(number.to_string()),
            _ => {}
        }
    }
    let mut found = Vec::new();
    walk(value, &settings(value.clone()).0, &mut found);
    found.retain(|text| text.len() > 3);
    found
}

/// Where in the settings something was hidden, such as `auth.password`.
pub fn paths(value: &Value) -> Vec<String> {
    fn walk(before: &Value, after: &Value, path: String, found: &mut Vec<String>) {
        match (before, after) {
            (Value::Object(before), Value::Object(after)) => {
                let below = |name: &String| if path.is_empty() { name.clone() } else { format!("{path}.{name}") };
                before.iter().filter_map(|(name, value)| Some((name, value, after.get(name)?))).for_each(|(name, one, other)| walk(one, other, below(name), found));
            }
            (Value::Array(before), Value::Array(after)) => {
                before.iter().zip(after).enumerate().for_each(|(index, (one, other))| walk(one, other, format!("{path}[{index}]"), found));
            }
            _ if before != after => found.push(path),
            _ => {}
        }
    }
    let mut found = Vec::new();
    walk(value, &settings(value.clone()).0, String::new(), &mut found);
    found
}

fn hide(value: &mut Value, secret: bool, hidden: &mut usize) {
    match value {
        Value::Object(map) => {
            // `{ name: DB_PASSWORD, value: … }`, as the variables of a container are written.
            let names_secret = map.get("name").and_then(Value::as_str).is_some_and(is_secret_name);
            // The `key` of a toleration or a label rule is a name.
            let rule = ["operator", "effect", "values"].iter().any(|field| map.contains_key(*field));
            for (name, value) in map.iter_mut() {
                let by_name = if name == "key" { !rule } else { is_secret_name(name) };
                let below = if is_reference(name) { false } else { secret || by_name || (names_secret && name == "value") };
                if is_reference(name) && value.is_object() {
                    continue;
                }
                hide(value, below, hidden);
            }
        }
        Value::Array(items) => {
            // `["--db-password", "…"]`
            let mut after_name = false;
            for item in items {
                let names_next = item.as_str().is_some_and(|text| text.starts_with('-') && !text.contains('=') && is_secret_name(text));
                hide(item, secret || after_name, hidden);
                after_name = names_next;
            }
        }
        Value::String(text) if !text.is_empty() && (secret || is_secret_text(text)) => {
            *value = Value::String(HIDDEN.to_string());
            *hidden += 1;
        }
        // A password can be made of digits only.
        Value::Number(_) if secret => {
            *value = Value::String(HIDDEN.to_string());
            *hidden += 1;
        }
        _ => {}
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/k8s/helm/hide.rs"]
mod tests;
