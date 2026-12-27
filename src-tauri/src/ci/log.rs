//! Text from a CI: whoever can push to the repository decides what is in it.

use crate::ci::host::{Answer, Failure};
use reqwest::Response;
use serde::Serialize;

/// Of the end, where the reason of a failure is.
const KEEP: usize = 256 * 1024;
const TOO_MUCH: usize = 50 * 1024 * 1024;
const LABEL: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Log {
    pub text: String,
    /// The beginning was left out.
    pub cut: bool,
}

pub async fn read(answer: Response) -> Answer<Log> {
    read_up_to(answer, KEEP, TOO_MUCH).await
}

async fn read_up_to(mut answer: Response, keep: usize, too_much: usize) -> Answer<Log> {
    let (mut end, mut size) = (Vec::new(), 0);
    while let Some(chunk) = answer.chunk().await.map_err(|_| Failure::other("The log stopped in the middle"))? {
        size += chunk.len();
        if size > too_much {
            return Err(Failure::other("The log is too big to show here. Open it at the git host."));
        }
        end.extend_from_slice(&chunk);
        if end.len() > 2 * keep {
            end.drain(..end.len() - keep);
        }
    }
    let cut = size > keep;
    if cut {
        end.drain(..end.len().saturating_sub(keep));
        // The first line is only half there.
        let line_end = end.iter().position(|byte| *byte == b'\n').map_or(0, |at| at + 1);
        end.drain(..line_end);
    }
    Ok(Log { text: clean(&String::from_utf8_lossy(&end)), cut })
}

/// Marks that change the direction of the text after them, so that it reads as something else.
fn turns_text(c: char) -> bool {
    matches!(c, '\u{200e}' | '\u{200f}' | '\u{061c}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn without_sequences(line: &str) -> String {
    let mut text = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        let kind = match c {
            '\u{1b}' => chars.next().unwrap_or_default(),
            '\u{9b}' => '[',
            '\u{90}' | '\u{9d}' => ']',
            '\t' | '\r' => {
                text.push(c);
                continue;
            }
            _ if c.is_control() || turns_text(c) => continue,
            _ => {
                text.push(c);
                continue;
            }
        };
        match kind {
            // Colors, cursor moves.
            '[' => while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {},
            // Titles, links, the clipboard: up to BEL or `ESC \`.
            ']' | 'P' | 'X' | '^' | '_' => {
                while let Some(c) = chars.next() {
                    if matches!(c, '\u{7}' | '\u{9c}') || (c == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                        break;
                    }
                }
            }
            ' '..='/' => while chars.next().is_some_and(|c| (' '..='/').contains(&c)) {},
            _ => {}
        }
    }
    text
}

/// As a terminal would end up showing it, without anything that steers a terminal.
pub fn clean(text: &str) -> String {
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| {
            let line = without_sequences(line);
            // A progress bar writes over itself; GitLab hides its own marks the same way.
            line.trim_end_matches('\r').rsplit('\r').next().unwrap_or_default().to_string()
        })
        .collect();
    lines.join("\n")
}

/// A name or a title: one line, not too long.
pub fn label(text: &str) -> String {
    clean(text).lines().next().unwrap_or_default().trim().chars().take(LABEL).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ci::testing::{serve, Reply};

    #[test]
    fn control_sequences_are_removed() {
        for (raw, shown) in [
            ("\u{1b}[31mred\u{1b}[0m\n\u{1b}[2J\u{1b}[Hnext", "red\nnext"),
            ("\u{1b}]0;title\u{7}a \u{1b}]52;c;ZXZpbA==\u{1b}\\b", "a b"),
            ("\u{1b}]8;;https://example.com\u{1b}\\link\u{1b}]8;;\u{1b}\\", "link"),
            // An unfinished sequence takes its own line at most.
            ("\u{1b}]0;never ends\nstill here", "\nstill here"),
            ("\u{9b}31mred \u{1b}(Bplain \u{0}\u{8}bell\u{7}", "red plain bell"),
            ("section_start:1560896352:test\r\u{1b}[0KRun the tests", "Run the tests"),
            ("10%\r50%\r100%\r\ndone", "100%\ndone"),
            ("safe\u{202e}txt.exe", "safetxt.exe"),
            ("a\tb – ü 日本", "a\tb – ü 日本"),
        ] {
            assert_eq!(clean(raw), shown, "{raw:?}");
        }
    }

    #[test]
    fn a_name_is_one_short_line() {
        assert_eq!(label(" fix\u{1b}[1m it \nmore"), "fix it");
        assert_eq!(label(&"x".repeat(5000)).len(), LABEL);
    }

    #[tokio::test]
    async fn only_the_end_of_a_long_log_is_kept() {
        let body = (0..1000).map(|n| format!("line {n}\n")).collect::<String>();
        let host = serve(vec![("GET /log", Reply::ok(&body))]).await;
        let get = || reqwest::get(format!("{}/log", host.address));
        let log = read_up_to(get().await.unwrap(), 100, 1_000_000).await.unwrap();
        assert!(log.cut && log.text.len() <= 100, "{log:?}");
        assert!(log.text.starts_with("line 9") && log.text.ends_with("line 999\n"), "{log:?}");
        let log = read_up_to(get().await.unwrap(), 1_000_000, 1_000_000).await.unwrap();
        assert_eq!((log.cut, log.text), (false, body.clone()));
        assert!(read_up_to(get().await.unwrap(), 100, 5000).await.unwrap_err().text.contains("too big"));
    }
}
