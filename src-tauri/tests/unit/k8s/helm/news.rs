use super::*;
use crate::charts::model::{Chart, ChartVersion};

const ADDRESS: &str = "https://charts.example.com";

fn source(error: Option<&str>) -> ChartSource {
    let versions = ["1.19.1", "1.18.2"].map(|version| ChartVersion { version: version.into(), ..Default::default() }).to_vec();
    let chart = Chart { name: "shop".into(), home: Some("javascript:alert(1)".into()), versions, ..Default::default() };
    ChartSource {
        id: "a".into(),
        address: ADDRESS.into(),
        username: None,
        found: serde_json::to_string(&[chart]).unwrap(),
        looked_at: None,
        tried_at: None,
        error: error.map(str::to_string),
    }
}

fn standing(installed: &str, chart: &str, error: Option<&str>) -> PackageNews {
    let release = HelmRelease { chart_version: Some(installed.into()), ..Default::default() };
    let noted = HelmSource { source: ADDRESS.into(), chart: chart.into() };
    judge(&release, Ok(Some(noted)), &[source(error)])
}

#[test]
fn finds_a_newer_version() {
    let news = standing("1.18.2", "shop", None);
    assert_eq!((news.standing, news.newest.as_deref(), news.large_jump), (Standing::Newer, Some("1.19.1"), false));
    assert!(standing("0.9.0", "shop", None).large_jump);
    assert_eq!(standing("1.19.1", "shop", None).standing, Standing::Newest);
    assert_eq!(news.home, None, "only a web address may be opened");
}

#[test]
fn a_silent_source_never_looks_like_up_to_date() {
    assert_eq!(standing("1.19.1", "shop", Some("no answer")).standing, Standing::NotKnown);
    assert_eq!(standing("1.18.2", "shop", Some("no answer")).standing, Standing::Newer);
    assert_eq!(standing("odd", "shop", None).standing, Standing::NotKnown);
    assert_eq!(standing("1.0.0", "other", Some("no answer")).standing, Standing::NotKnown);
}

#[test]
fn says_what_is_missing() {
    let release = HelmRelease::default();
    assert_eq!(judge(&release, Ok(None), &[]).standing, Standing::SourceNotKnown);
    assert_eq!(judge(&release, Err("odd".into()), &[]).problem.as_deref(), Some("odd"));
    let elsewhere = HelmSource { source: "https://other.example.com".into(), chart: "shop".into() };
    assert_eq!(judge(&release, Ok(Some(elsewhere)), &[source(None)]).standing, Standing::SourceNotListed);
    assert_eq!(standing("1.0.0", "other", None).standing, Standing::ChartNotThere);
}
