//! The settings a person edited. Hidden passwords come back as `(hidden)`, and get their value
//! from what is installed.

use super::hide::{self, HIDDEN};
use super::yaml::ambiguous_line;
use serde_json::Value;

fn has_hidden(value: &Value) -> bool {
    match value {
        Value::String(text) => text == HIDDEN,
        Value::Array(items) => items.iter().any(has_hidden),
        Value::Object(map) => map.values().any(has_hidden),
        _ => false,
    }
}

fn missing(path: &str) -> String {
    format!("{path} says {HIDDEN}, and there is no earlier value for it. Type the value.")
}

fn restore(new: &mut Value, old: Option<&Value>, path: &str) -> Result<(), String> {
    if !has_hidden(new) {
        return Ok(());
    }
    match new {
        Value::Object(map) => {
            for (name, value) in map.iter_mut() {
                restore(value, old.and_then(|old| old.get(name)), &format!("{path}.{name}"))?;
            }
        }
        Value::Array(items) => {
            let before = old.and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
            for (index, item) in items.iter_mut().enumerate() {
                // Items can be moved or removed, so the place alone does not say which one it was.
                let same: Vec<&Value> = before.iter().filter(|old| hide::settings((*old).clone()).0 == *item || is_named_like(old, item)).collect();
                let old = same.first().filter(|first| same.iter().all(|one| one == *first));
                restore(item, old.copied(), &format!("{path}[{index}]"))?;
            }
        }
        Value::String(_) => {
            *new = old.filter(|old| old.is_string() || old.is_number()).cloned().ok_or_else(|| missing(path.trim_start_matches('.')))?;
        }
        _ => {}
    }
    Ok(())
}

fn is_named_like(old: &Value, new: &Value) -> bool {
    matches!((old.get("name"), new.get("name")), (Some(old), Some(new)) if old.is_string() && old == new)
}

/// The settings for Helm, from the text of the person and what is installed now.
pub fn complete(text: &str, installed: Option<&Value>) -> Result<Value, String> {
    if let Some(line) = ambiguous_line(text) {
        return Err(format!("Line {line} of the settings has a plain yes, no, on or off. Write true or false, or put it in quotes when it is text."));
    }
    let mut settings: Value = serde_norway::from_str(text).map_err(|e| format!("The settings are not valid YAML: {e}"))?;
    if settings.is_null() {
        settings = Value::Object(Default::default());
    }
    if !settings.is_object() {
        return Err("The settings must be a list of names and values, such as replicaCount: 2".to_string());
    }
    restore(&mut settings, installed, "")?;
    Ok(settings)
}

#[cfg(test)]
#[path = "../../../tests/unit/k8s/helm/settings.rs"]
mod tests;
