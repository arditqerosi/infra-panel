//! Kubernetes resource quantities (`250m`, `1.5`, `128Mi`, `2G`) as plain numbers.

/// CPU in millicores.
pub fn cpu_millis(quantity: &str) -> Option<i64> {
    let q = quantity.trim();
    let (number, scale) = if let Some(n) = q.strip_suffix('n') {
        (n, 1e-6)
    } else if let Some(n) = q.strip_suffix('u') {
        (n, 1e-3)
    } else if let Some(n) = q.strip_suffix('m') {
        (n, 1.0)
    } else {
        (q, 1000.0)
    };
    number.parse::<f64>().ok().map(|v| (v * scale).round() as i64)
}

/// Memory or storage in bytes.
pub fn bytes(quantity: &str) -> Option<i64> {
    const SUFFIXES: [(&str, f64); 13] = [
        ("Ki", 1024.0),
        ("Mi", 1048576.0),
        ("Gi", 1073741824.0),
        ("Ti", 1099511627776.0),
        ("Pi", 1125899906842624.0),
        ("Ei", 1152921504606846976.0),
        ("k", 1e3),
        ("M", 1e6),
        ("G", 1e9),
        ("T", 1e12),
        ("P", 1e15),
        ("E", 1e18),
        ("m", 1e-3),
    ];
    let q = quantity.trim();
    for (suffix, scale) in SUFFIXES {
        if let Some(number) = q.strip_suffix(suffix) {
            // `1e3` is a number, not "1" with an exa suffix.
            if let Ok(value) = number.parse::<f64>() {
                return Some((value * scale).round() as i64);
            }
        }
    }
    q.parse::<f64>().ok().map(|v| v.round() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_cpu() {
        assert_eq!(cpu_millis("250m"), Some(250));
        assert_eq!(cpu_millis("1"), Some(1000));
        assert_eq!(cpu_millis("0.5"), Some(500));
        assert_eq!(cpu_millis("624143551n"), Some(624));
        assert_eq!(cpu_millis("1500u"), Some(2));
        assert_eq!(cpu_millis("abc"), None);
    }

    #[test]
    fn reads_memory() {
        assert_eq!(bytes("128Mi"), Some(134217728));
        assert_eq!(bytes("1Gi"), Some(1073741824));
        assert_eq!(bytes("429388Ki"), Some(439693312));
        assert_eq!(bytes("2G"), Some(2000000000));
        assert_eq!(bytes("1000"), Some(1000));
        assert_eq!(bytes("1e3"), Some(1000));
        assert_eq!(bytes("x"), None);
    }
}
