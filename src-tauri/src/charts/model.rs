use serde::{Deserialize, Deserializer, Serialize};
use sqlx::FromRow;

/// A place that Helm charts come from. What was found there can be lost without harm.
#[derive(Debug, Clone, FromRow)]
pub struct ChartSource {
    pub id: String,
    /// `https://…` of a chart repository, or `oci://…` of one chart in a registry.
    pub address: String,
    pub username: Option<String>,
    /// The charts found last, as JSON.
    pub found: String,
    pub looked_at: Option<String>,
    pub tried_at: Option<String>,
    /// Why the last look failed. What was found before it is kept.
    pub error: Option<String>,
}

impl ChartSource {
    pub fn charts(&self) -> Vec<Chart> {
        serde_json::from_str(&self.found).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Chart {
    pub name: String,
    pub about: Option<String>,
    pub home: Option<String>,
    /// Its maker gave it up.
    pub deprecated: bool,
    /// Newest first, without test versions, and never empty.
    pub versions: Vec<ChartVersion>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChartVersion {
    pub version: String,
    pub app_version: Option<String>,
    pub created: Option<String>,
    /// Where the file is, for a chart repository.
    pub url: Option<String>,
    pub digest: Option<String>,
}

/// For the window: a source with the newest version of each chart.
#[derive(Debug, Serialize)]
pub struct SourceView {
    pub id: String,
    pub address: String,
    pub username: Option<String>,
    pub looked_at: Option<String>,
    pub error: Option<String>,
    /// When something new came out last.
    pub newest_at: Option<String>,
    /// Nothing new for more than a year.
    pub quiet: bool,
    pub charts: Vec<ChartView>,
}

#[derive(Debug, Serialize)]
pub struct ChartView {
    pub name: String,
    pub about: Option<String>,
    pub home: Option<String>,
    pub deprecated: bool,
    pub newest: ChartVersion,
}

/// A chart's author can write a version without quotes, which YAML then reads as a number.
pub fn text<'de, D: Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Text {
        Text(String),
        Whole(i64),
        Number(f64),
        Other(serde::de::IgnoredAny),
    }
    Ok(match Option::<Text>::deserialize(from)? {
        Some(Text::Text(text)) => Some(text).filter(|text| !text.is_empty()),
        Some(Text::Whole(number)) => Some(number.to_string()),
        Some(Text::Number(number)) => Some(number.to_string()),
        Some(Text::Other(_)) | None => None,
    })
}
