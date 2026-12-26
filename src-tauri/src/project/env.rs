//! A project's own environment variables. They live in the OS keychain and reach the server only
//! as a file next to the Compose file, written just before a deploy and readable by its owner.
//! Compose uses them to fill in `${NAME}`; a container sees one when the Compose file passes it.

use crate::error::CmdResult;
use crate::secrets;
use std::collections::BTreeMap;

pub const ENV_FILE: &str = ".env.panel";

pub fn account(project_id: &str) -> String {
    format!("project:{project_id}:env")
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub fn load(project_id: &str) -> Result<BTreeMap<String, String>, String> {
    match secrets::get(&account(project_id))? {
        Some(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("Saved variables cannot be read: {e}")),
        None => Ok(BTreeMap::new()),
    }
}

pub fn save(project_id: &str, variables: &BTreeMap<String, String>) -> Result<(), String> {
    if variables.is_empty() {
        return secrets::delete(&account(project_id));
    }
    let bytes = serde_json::to_vec(variables).map_err(|e| e.to_string())?;
    secrets::set(&account(project_id), &bytes)
}

pub fn forget(project_id: &str) {
    let _ = secrets::delete(&account(project_id));
}

/// The variables as Compose reads them. Double quotes with escapes, so no value is expanded or
/// ends early.
pub fn render(variables: &BTreeMap<String, String>) -> String {
    variables
        .iter()
        .map(|(name, value)| {
            let mut text = String::with_capacity(value.len());
            for c in value.chars() {
                match c {
                    '\\' => text.push_str("\\\\"),
                    '"' => text.push_str("\\\""),
                    '$' => text.push_str("\\$"),
                    '\n' => text.push_str("\\n"),
                    '\r' => text.push_str("\\r"),
                    other => text.push(other),
                }
            }
            format!("{name}=\"{text}\"\n")
        })
        .collect()
}

/// Names only: a saved value is never sent back to the window.
#[tauri::command]
pub async fn list_project_env(project_id: String) -> CmdResult<Vec<String>> {
    Ok(load(&project_id)?.into_keys().collect())
}

/// Without a value the variable is removed.
#[tauri::command]
pub async fn set_project_env(project_id: String, name: String, value: Option<String>) -> CmdResult<Vec<String>> {
    if !valid_name(&name) {
        return Err(format!("'{name}' is not a valid variable name"));
    }
    let mut variables = load(&project_id)?;
    match value {
        Some(value) => variables.insert(name, value),
        None => variables.remove(&name),
    };
    save(&project_id, &variables)?;
    Ok(variables.into_keys().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_quoted_for_compose() {
        let variables = BTreeMap::from([
            ("A".to_string(), "plain".to_string()),
            ("B".to_string(), "it's \"$HOME\" \\ two\nlines".to_string()),
        ]);
        assert_eq!(
            render(&variables),
            "A=\"plain\"\nB=\"it's \\\"\\$HOME\\\" \\\\ two\\nlines\"\n"
        );
    }

    #[test]
    fn names_are_checked() {
        assert!(valid_name("DB_URL2"));
        for bad in ["", "2A", "A-B", "A B", "A;B"] {
            assert!(!valid_name(bad), "{bad}");
        }
    }
}
