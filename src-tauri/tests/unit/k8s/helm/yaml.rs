use super::*;
use serde_json::json;

#[test]
fn text_stays_text_for_every_reader() {
    let value = json!({ "a": "2024_10", "b": ["on", "Yes", "plain"], "c": "0123", "d": "1e3", "e": true, "f": 5, "g": "1.2.3", "h": "two\nlines: on\n" });
    let yaml = write(&value).unwrap();
    for quoted in ["a: \"2024_10\"", "- \"on\"", "- \"Yes\"", "- plain", "c: \"0123\"", "d: \"1e3\"", "e: true", "f: 5"] {
        assert!(yaml.contains(quoted), "{quoted} in {yaml}");
    }
    assert_eq!(serde_norway::from_str::<Value>(&yaml).unwrap(), value);
    assert_eq!(ambiguous_line(&yaml), None, "what the app writes, it accepts");
}

#[test]
fn a_plain_no_is_asked_about() {
    for (yaml, line) in [("a: 1\nenabled: no\n", 2), ("a: { b: off }", 1), ("- on", 1), ("a: [yes, x]", 1), ("a: No # really", 1)] {
        assert_eq!(ambiguous_line(yaml), Some(line), "{yaml}");
    }
    for fine in ["a: \"no\"", "a: false", "# a: no", "a: nothing", "config: |\n  debug: on\n\n  x: no\nb: 1", "on: 1", "a: 'off'"] {
        assert_eq!(ambiguous_line(fine), None, "{fine}");
    }
}
