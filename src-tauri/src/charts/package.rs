//! What is inside a chart's file.

use flate2::read::GzDecoder;
use serde_json::Value;
use std::io::Read;
use std::path::{Component, Path};

/// The unpacked files that are read. A small file can unpack to a thousand times as much.
const MAX_UNPACKED: u64 = 64 << 20;

#[derive(Debug, Default, PartialEq)]
pub struct Contents {
    /// `values.yaml`, with the comments of its maker.
    pub defaults: String,
    /// The object types in `crds/`, of the chart and of the charts in it. Helm installs them once
    /// and never updates them.
    pub types: Vec<Value>,
}

/// `shop/crds/a.yaml` and `shop/charts/db/crds/a.yaml`
fn is_types(parts: &[&str]) -> bool {
    let yaml = parts.last().is_some_and(|name| name.ends_with(".yaml") || name.ends_with(".yml"));
    let mut rest = parts.get(1..).unwrap_or_default();
    while rest.first() == Some(&"charts") && rest.len() > 2 {
        rest = &rest[2..];
    }
    yaml && rest.first() == Some(&"crds") && rest.len() > 1
}

pub fn read(chart: &[u8]) -> Result<Contents, String> {
    let broken = |_| "The chart's file cannot be read".to_string();
    let mut archive = tar::Archive::new(GzDecoder::new(chart).take(MAX_UNPACKED));
    let mut contents = Contents::default();
    for entry in archive.entries().map_err(broken)? {
        let mut entry = entry.map_err(broken)?;
        let path = entry.path().map_err(broken)?.into_owned();
        let parts: Vec<&str> = Path::new(&path)
            .components()
            .filter(|part| *part != Component::CurDir)
            .filter_map(|part| part.as_os_str().to_str())
            .collect();
        let defaults = parts.len() == 2 && parts[1] == "values.yaml";
        if !defaults && !is_types(&parts) {
            continue;
        }
        let mut text = String::new();
        entry.read_to_string(&mut text).map_err(broken)?;
        if defaults {
            contents.defaults = text;
        } else {
            contents.types.extend(crate::k8s::helm::objects(&text)?.into_iter().filter(|one| one["kind"] == "CustomResourceDefinition"));
        }
    }
    Ok(contents)
}

#[cfg(test)]
#[path = "../../tests/unit/charts/package.rs"]
mod tests;
