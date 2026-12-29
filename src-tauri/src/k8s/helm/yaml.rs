//! Settings as YAML that every reader understands alike. Helm reads the older YAML, where a plain
//! `on` is true and a plain `2024_10` is a number; this app reads the newer one, where both are text.

use serde_json::Value;

const WORDS: [&str; 6] = ["y", "n", "yes", "no", "on", "off"];

fn is_word(text: &str) -> bool {
    WORDS.iter().any(|word| text.eq_ignore_ascii_case(word))
}

/// Text that the older YAML may take for something else.
fn needs_quotes(text: &str) -> bool {
    is_word(text) || (text.starts_with(|c: char| c.is_ascii_digit() || "+-.".contains(c)) && text.chars().all(|c| c.is_ascii_hexdigit() || "_.+-:xobXOBTZ ".contains(c)))
}

fn mark(value: &mut Value, start: &str, texts: &mut Vec<String>) {
    match value {
        Value::Object(map) => map.values_mut().for_each(|value| mark(value, start, texts)),
        Value::Array(items) => items.iter_mut().for_each(|item| mark(item, start, texts)),
        Value::String(text) if needs_quotes(text) => {
            let marker = format!("{start}{}x", texts.len());
            texts.push(std::mem::replace(text, marker));
        }
        _ => {}
    }
}

pub fn write(value: &Value) -> Result<String, String> {
    let start = format!("q{}x", uuid::Uuid::new_v4().simple());
    let (mut value, mut texts) = (value.clone(), Vec::new());
    mark(&mut value, &start, &mut texts);
    let mut yaml = serde_norway::to_string(&value).map_err(|_| "The settings cannot be shown as YAML")?;
    for (index, text) in texts.iter().enumerate() {
        yaml = yaml.replace(&format!("{start}{index}x"), &Value::String(text.clone()).to_string());
    }
    Ok(yaml)
}

/// A plain `no` is false to Helm and text to this app. Nobody can tell what the person means.
pub fn ambiguous_line(yaml: &str) -> Option<usize> {
    let mut block: Option<usize> = None;
    for (index, line) in yaml.lines().enumerate() {
        let indent = line.len() - line.trim_start().len();
        if line.trim().is_empty() || block.is_some_and(|start| indent > start) {
            continue;
        }
        let text = line.split(" #").next().unwrap_or_default().trim_end();
        let starts_block = text.trim_end_matches(|c: char| c.is_ascii_digit() || c == '+' || c == '-').ends_with([' ', '|', '>'])
            && text.rsplit(' ').next().is_some_and(|last| last.starts_with(['|', '>']));
        block = starts_block.then_some(indent);
        let plain = |part: &str| is_word(part.rsplit_once(": ").map_or(part.trim().trim_start_matches("- "), |(_, value)| value).trim());
        let is_value = text.contains(": ") || text.trim_start().starts_with("- ");
        if is_value && !text.trim_start().starts_with('#') && text.split(['{', '}', '[', ']', ',']).any(plain) {
            return Some(index + 1);
        }
    }
    None
}

#[cfg(test)]
#[path = "../../../tests/unit/k8s/helm/yaml.rs"]
mod tests;
