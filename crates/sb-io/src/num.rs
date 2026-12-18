//! Number parsing (Dutch and English notation) and Dutch formatting helpers.

/// Round to `d` decimals.
pub fn round(v: f64, d: i32) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    let f = 10f64.powi(d);
    (v * f).round() / f
}

pub fn round1(v: f64) -> f64 {
    round(v, 1)
}

pub fn round2(v: f64) -> f64 {
    round(v, 2)
}

/// Dutch decimal notation: `nl(3.6, 1)` -> `"3,6"`. Thousands get a dot: `nl(12500.0, 0)` -> `"12.500"`.
pub fn nl(v: f64, decimals: usize) -> String {
    let v = if v.is_finite() { v } else { 0.0 };
    let s = format!("{:.*}", decimals, v.abs());
    let (int, frac) = match s.split_once('.') {
        Some((i, f)) => (i.to_string(), Some(f.to_string())),
        None => (s.clone(), None),
    };
    let mut grouped = String::with_capacity(int.len() + int.len() / 3);
    let bytes = int.as_bytes();
    for (i, c) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            grouped.push('.');
        }
        grouped.push(*c as char);
    }
    let neg = v < 0.0 && s.chars().any(|c| c.is_ascii_digit() && c != '0');
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    out.push_str(&grouped);
    if let Some(f) = frac {
        out.push(',');
        out.push_str(&f);
    }
    out
}

/// Dutch notation without trailing zero decimals: `nl_auto(3.0, 1)` -> `"3"`, `nl_auto(3.25, 1)` -> `"3,3"`.
pub fn nl_auto(v: f64, max_decimals: usize) -> String {
    let r = round(v, max_decimals as i32);
    if (r - r.round()).abs() < 1e-9 {
        return nl(r, 0);
    }
    let s = nl(r, max_decimals);
    // only the decimals after the (single) decimal comma are trimmed, never thousands
    if s.contains(',') {
        s.trim_end_matches('0').trim_end_matches(',').to_string()
    } else {
        s
    }
}

/// Signed Dutch number: `+3,6` / `-6`.
pub fn nl_signed(v: f64, max_decimals: usize) -> String {
    let s = nl_auto(v, max_decimals);
    if v > 0.0 && !s.starts_with('+') {
        format!("+{s}")
    } else {
        s
    }
}

/// Parse a number as typed in a spreadsheet: `385`, `38,5`, `1.234,5`, `1,234.5`, `385 mm`, ` 6.4kg`.
pub fn parse_number(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let mut start = None;
    let mut end = 0;
    for (i, c) in s.char_indices() {
        let numeric = c.is_ascii_digit() || c == '.' || c == ',';
        let sign = (c == '-' || c == '+') && start.is_none();
        if start.is_none() {
            if numeric || sign {
                start = Some(i);
                end = i + c.len_utf8();
            } else if !c.is_whitespace() && c != '€' && c != '±' && c != '~' && c != '≈' {
                return None;
            }
        } else if numeric {
            end = i + c.len_utf8();
        } else {
            break;
        }
    }
    let raw = &s[start?..end];
    let (neg, digits) = match raw.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, raw.strip_prefix('+').unwrap_or(raw)),
    };
    if !digits.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let has_dot = digits.contains('.');
    let has_comma = digits.contains(',');
    let normalised: String = if has_dot && has_comma {
        let last_dot = digits.rfind('.').unwrap_or(0);
        let last_comma = digits.rfind(',').unwrap_or(0);
        if last_comma > last_dot {
            digits.replace('.', "").replace(',', ".")
        } else {
            digits.replace(',', "")
        }
    } else if has_comma {
        if digits.matches(',').count() > 1 {
            digits.replace(',', "")
        } else {
            digits.replace(',', ".")
        }
    } else if digits.matches('.').count() > 1 {
        digits.replace('.', "")
    } else {
        digits.to_string()
    };
    let v: f64 = normalised.trim_end_matches('.').parse().ok()?;
    Some(if neg { -v } else { v })
}

/// Truthy spreadsheet values: ja/yes/y/j/true/1/x/waar/✓.
pub fn parse_bool(s: &str) -> Option<bool> {
    let t = s.trim().to_lowercase();
    match t.as_str() {
        "ja" | "j" | "yes" | "y" | "true" | "waar" | "1" | "x" | "✓" | "✔" | "v" | "wahr"
        | "oui" => Some(true),
        "nee" | "n" | "no" | "false" | "onwaar" | "0" | "-" | "" | "nein" | "non" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_numbers() {
        assert_eq!(parse_number("385"), Some(385.0));
        assert_eq!(parse_number("38,5"), Some(38.5));
        assert_eq!(parse_number("1.234,5"), Some(1234.5));
        assert_eq!(parse_number("1,234.5"), Some(1234.5));
        assert_eq!(parse_number("385 mm"), Some(385.0));
        assert_eq!(parse_number(" 6.4kg"), Some(6.4));
        assert_eq!(parse_number("-6"), Some(-6.0));
        assert_eq!(parse_number("abc"), None);
        assert_eq!(parse_number(""), None);
        assert_eq!(parse_number("1.200.000"), Some(1_200_000.0));
    }

    #[test]
    fn formats_dutch() {
        assert_eq!(nl(3.6, 1), "3,6");
        assert_eq!(nl(12500.0, 0), "12.500");
        assert_eq!(nl(-6.0, 0), "-6");
        assert_eq!(nl_auto(3.0, 1), "3");
        assert_eq!(nl_auto(6.4, 3), "6,4");
        assert_eq!(nl_auto(1234.5, 2), "1.234,5");
        assert_eq!(nl_auto(1200.0, 2), "1.200");
        assert_eq!(nl_signed(3.6, 1), "+3,6");
        assert_eq!(nl(1234567.891, 2), "1.234.567,89");
    }

    #[test]
    fn parses_bools() {
        assert_eq!(parse_bool("Ja"), Some(true));
        assert_eq!(parse_bool("nee"), Some(false));
        assert_eq!(parse_bool("x"), Some(true));
        assert_eq!(parse_bool("misschien"), None);
    }
}
