//! The output of a login shell, without what the shell itself prints around it.


pub(super) const START_MARKER: &str = "<<<CMD_START_7x9k>>>";
pub(super) const END_MARKER: &str = "<<<CMD_END_7x9k>>>";

pub(super) fn strip_ansi_codes(s: &str) -> String {
    let mut result = String::new();
    let mut chars = s.chars().peekable();

    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                while let Some(&next) = chars.peek() {
                    chars.next();
                    if next.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else if c == '\r' {
            // skip
        } else {
            result.push(c);
        }
    }

    result
}

pub(super) fn extract_between_markers(output: &str) -> String {
    if let Some(start_idx) = output.find(START_MARKER) {
        let after_start = &output[start_idx + START_MARKER.len()..];
        if let Some(end_idx) = after_start.find(END_MARKER) {
            return after_start[..end_idx].trim().to_string();
        }
    }
    strip_ansi_codes(output).trim().to_string()
}
