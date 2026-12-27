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
#[path = "../../tests/unit/ci/log.rs"]
mod tests;
