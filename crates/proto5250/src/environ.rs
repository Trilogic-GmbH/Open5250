//! Parse NEW-ENVIRON IS payloads (RFC 1572).

use crate::codes::{ENV_IS, ENV_USERVAR, ENV_VALUE, ENV_VAR};

/// Extract a USERVAR/VAR value by name (case-sensitive ASCII).
pub fn environ_var(raw: &[u8], name: &str) -> Option<String> {
    let vars = parse_new_environ(raw);
    vars.into_iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v)
}

/// Parse `IS` / variable list into `(name, value)` pairs.
pub fn parse_new_environ(raw: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut i = 0;
    if raw.first() == Some(&ENV_IS) {
        i = 1;
    }
    while i < raw.len() {
        match raw[i] {
            ENV_VAR | ENV_USERVAR => {
                i += 1;
                let name_start = i;
                while i < raw.len() && !matches!(raw[i], ENV_VAR | ENV_USERVAR | ENV_VALUE) {
                    i += 1;
                }
                let name = String::from_utf8_lossy(&raw[name_start..i]).into_owned();
                let mut value = String::new();
                if i < raw.len() && raw[i] == ENV_VALUE {
                    i += 1;
                    let value_start = i;
                    while i < raw.len() && !matches!(raw[i], ENV_VAR | ENV_USERVAR) {
                        i += 1;
                    }
                    value = String::from_utf8_lossy(&raw[value_start..i]).into_owned();
                }
                if !name.is_empty() {
                    out.push((name, value));
                }
            }
            _ => i += 1,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_devname_uservar() {
        let mut raw = vec![ENV_IS, ENV_USERVAR];
        raw.extend(b"DEVNAME");
        raw.push(ENV_VALUE);
        raw.extend(b"SCAN01");
        assert_eq!(environ_var(&raw, "DEVNAME").as_deref(), Some("SCAN01"));
    }
}
