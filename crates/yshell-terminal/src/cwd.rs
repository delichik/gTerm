//! Shell working-directory reports (OSC 7 and OSC 9;9).
//!
//! Terminals do not know a shell's working directory unless the shell (or its
//! prompt integration) reports it. Two formats are common enough to support:
//!
//! * OSC 7 — `ESC ] 7 ; file://<host>/<path> ST` (BEL or ST terminated). The
//!   path is usually percent-encoded; Windows shells report `/C:/Users/name`
//!   or `file:///C:/Users/name`.
//! * OSC 9;9 — `ESC ] 9 ; 9 ; <path> ST`, used by Windows Terminal / PowerShell.
//!
//! Only absolute paths are accepted. Everything else (relative paths, other
//! OSC 7 schemes, malformed escapes) is ignored by the caller.

/// Normalizes a shell-reported working directory.
///
/// POSIX paths keep forward slashes and lose trailing slashes (except `/`).
/// Windows drive paths are rewritten to `X:/...` with a forward slash after
/// the upper-case drive letter. Relative, empty, or NUL-containing input
/// returns `None`.
#[must_use]
pub fn normalize_reported_cwd(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.contains('\0') {
        return None;
    }
    let bytes = raw.as_bytes();
    // Windows drive path: `C:\...`, `C:/...`, or a bare `C:/`.
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        if bytes.len() < 3 || !matches!(bytes[2], b'\\' | b'/') {
            // `C:` alone is drive-relative, not absolute.
            return None;
        }
        let mut normalized = String::with_capacity(raw.len());
        normalized.push(char::from(bytes[0].to_ascii_uppercase()));
        normalized.push(':');
        let mut any_component = false;
        for part in raw[2..].split(['\\', '/']).filter(|part| !part.is_empty()) {
            normalized.push('/');
            normalized.push_str(part);
            any_component = true;
        }
        if !any_component {
            normalized.push('/');
        }
        return Some(normalized);
    }
    // UNC paths (`\\server\share`): normalize separators so the result is a
    // recognizable absolute path. Callers decide whether they can use it.
    if raw.starts_with("\\\\") {
        let replaced = raw.replace('\\', "/");
        let trimmed = replaced.trim_end_matches('/');
        return (!trimmed.is_empty()).then(|| trimmed.to_owned());
    }
    if raw.starts_with('/') {
        let trimmed = raw.trim_end_matches('/');
        if trimmed.is_empty() {
            return Some("/".to_owned());
        }
        return Some(trimmed.to_owned());
    }
    None
}

/// Parses an OSC 7 payload (`file://<host>/<path>`) into a normalized cwd.
///
/// Non-`file://` URIs, URIs without a path, and relative paths return `None`.
#[must_use]
pub fn parse_osc7_cwd(uri: &str) -> Option<String> {
    let prefix = uri.as_bytes().get(..7)?;
    if !prefix.eq_ignore_ascii_case(b"file://") {
        return None;
    }
    let rest = &uri[7..];
    // `file://<authority><path>` — the path starts at the first `/`.
    let slash = rest.find('/')?;
    let authority = &rest[..slash];
    let path_part = &rest[slash..];
    let mut candidate = percent_decode(path_part)?;
    // Some Windows terminals put the drive in the authority: `file://C:/Users`.
    if is_drive_prefix(authority) {
        candidate = format!("{authority}{candidate}");
    }
    // `/C:/Users/name` → `C:/Users/name`.
    if let Some(stripped) = strip_leading_slash_before_drive(&candidate) {
        candidate = stripped.to_owned();
    }
    if is_drive_path(&candidate) {
        // A Windows shell may percent-encode or pass backslashes verbatim.
        candidate = candidate.replace('\\', "/");
    }
    normalize_reported_cwd(&candidate)
}

/// Parses an OSC 9;9 payload (`<path>`, already stripped of the `9;9;` prefix)
/// into a normalized cwd.
#[must_use]
pub fn parse_osc9_9_cwd(path: &str) -> Option<String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = if trimmed.starts_with("\\\\") || is_drive_path(trimmed) {
        trimmed.replace('\\', "/")
    } else {
        trimmed.to_owned()
    };
    normalize_reported_cwd(&candidate)
}

fn is_drive_prefix(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn is_drive_path(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\')
}

/// `"/C:/Users"` → `Some("C:/Users")`; other inputs → `None`.
fn strip_leading_slash_before_drive(value: &str) -> Option<&str> {
    let bytes = value.as_bytes();
    if bytes.len() >= 4
        && bytes[0] == b'/'
        && bytes[1].is_ascii_alphabetic()
        && bytes[2] == b':'
        && matches!(bytes[3], b'/' | b'\\')
    {
        Some(&value[1..])
    } else {
        None
    }
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) =
                (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
            {
                decoded.push((high << 4) | low);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(decoded).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn osc7_accepts_posix_file_uris_and_percent_decoding() {
        assert_eq!(
            parse_osc7_cwd("file://host.example/home/user"),
            Some("/home/user".to_owned())
        );
        assert_eq!(
            parse_osc7_cwd("file:///home/user"),
            Some("/home/user".to_owned())
        );
        assert_eq!(
            parse_osc7_cwd("file://host/home/my%20user/src%2Btests"),
            Some("/home/my user/src+tests".to_owned())
        );
        assert_eq!(parse_osc7_cwd("file://host/"), Some("/".to_owned()));
        assert_eq!(
            parse_osc7_cwd("FILE://host/var/log/"),
            Some("/var/log".to_owned())
        );
    }

    #[test]
    fn osc7_maps_windows_drive_forms_to_forward_slash_drive_paths() {
        assert_eq!(
            parse_osc7_cwd("file://host/C:/Users/name"),
            Some("C:/Users/name".to_owned())
        );
        assert_eq!(
            parse_osc7_cwd("file:///C:/Users/name"),
            Some("C:/Users/name".to_owned())
        );
        assert_eq!(
            parse_osc7_cwd("file:///c%3A/Users/name/"),
            Some("C:/Users/name".to_owned())
        );
        assert_eq!(
            parse_osc7_cwd("file://C:/Users/name"),
            Some("C:/Users/name".to_owned())
        );
        assert_eq!(
            parse_osc7_cwd("file://host/C:/Users/my%20name"),
            Some("C:/Users/my name".to_owned())
        );
    }

    #[test]
    fn osc7_ignores_other_schemes_relative_and_malformed_uris() {
        assert_eq!(parse_osc7_cwd("http://host/home/user"), None);
        assert_eq!(parse_osc7_cwd("file://host"), None);
        assert_eq!(parse_osc7_cwd("file://"), None);
        assert_eq!(parse_osc7_cwd("/home/user"), None);
        assert_eq!(parse_osc7_cwd(""), None);
        // A literal `%` that is not an escape is kept instead of dropping the report.
        assert_eq!(
            parse_osc7_cwd("file://host/tmp/100%"),
            Some("/tmp/100%".to_owned())
        );
    }

    #[test]
    fn osc9_9_accepts_unix_and_windows_absolute_paths() {
        assert_eq!(
            parse_osc9_9_cwd("/home/user"),
            Some("/home/user".to_owned())
        );
        assert_eq!(
            parse_osc9_9_cwd(r"C:\Users\name"),
            Some("C:/Users/name".to_owned())
        );
        assert_eq!(
            parse_osc9_9_cwd("c:/Users/name/"),
            Some("C:/Users/name".to_owned())
        );
        assert_eq!(parse_osc9_9_cwd(r"C:\"), Some("C:/".to_owned()));
    }

    #[test]
    fn osc9_9_rejects_relative_and_empty_paths() {
        assert_eq!(parse_osc9_9_cwd("Users\\name"), None);
        assert_eq!(parse_osc9_9_cwd("./src"), None);
        assert_eq!(parse_osc9_9_cwd(""), None);
        assert_eq!(parse_osc9_9_cwd("   "), None);
        assert_eq!(parse_osc9_9_cwd("C:"), None);
    }
}
