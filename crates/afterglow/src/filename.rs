//! Filename sanitization (spec §8.3).

fn reserved_stem(stem: &str) -> bool {
    let u = stem.to_ascii_uppercase();
    matches!(
        u.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn extension_for(media_type: &str) -> &'static str {
    match media_type {
        "application/pdf" => ".pdf",
        "image/png" => ".png",
        "image/jpeg" => ".jpg",
        "image/webp" => ".webp",
        _ => "",
    }
}

fn has_matching_ext(name: &str, media_type: &str) -> bool {
    let ext = extension_for(media_type);
    if ext.is_empty() {
        return true;
    }
    name.to_ascii_lowercase().ends_with(ext)
}

/// Sanitize a server-proposed filename for a save dialog (spec §8.3).
pub fn sanitize_filename(name: &str, media_type: &str) -> String {
    // 1. Strip controls and path/reserved punctuation.
    let mut s: String = name
        .chars()
        .filter(|c| {
            let u = *c as u32;
            if u <= 0x1F || u == 0x7F {
                return false;
            }
            !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        .collect();

    // 2. Trim spaces and dots.
    while s.starts_with(' ') || s.starts_with('.') {
        s.remove(0);
    }
    while s.ends_with(' ') || s.ends_with('.') {
        s.pop();
    }

    // Stem without extension for reserved check.
    let (stem, _) = match s.rfind('.') {
        Some(i) => (&s[..i], &s[i..]),
        None => (s.as_str(), ""),
    };

    // 3. Empty or reserved → dokument
    if s.is_empty() || reserved_stem(stem) {
        s = "dokument".into();
    }

    // 4. Ensure media extension.
    if !has_matching_ext(&s, media_type) {
        let ext = extension_for(media_type);
        if !ext.is_empty() {
            s.push_str(ext);
        }
    }

    // 5. Max 120 chars, keep extension.
    if s.chars().count() > 120 {
        let ext = extension_for(media_type);
        let keep_ext = if has_matching_ext(&s, media_type) && !ext.is_empty() {
            ext
        } else if let Some(i) = s.rfind('.') {
            &s[i..]
        } else {
            ""
        };
        let max_stem = 120 - keep_ext.chars().count();
        let stem: String = s
            .chars()
            .take(s.chars().count().saturating_sub(keep_ext.chars().count()))
            .take(max_stem)
            .collect();
        s = format!("{stem}{keep_ext}");
    }

    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annex_a5_7() {
        assert_eq!(
            sanitize_filename(r"..\..\Windows\CON.pdf", "application/pdf"),
            "WindowsCON.pdf"
        );
    }

    #[test]
    fn annex_a5_8() {
        assert_eq!(
            sanitize_filename("con.pdf", "application/pdf"),
            "dokument.pdf"
        );
    }
}
