//! Small numeric helpers shared by the solver modules.

/// Geometric tolerance (mm). Boxes that touch are not overlapping; a box that sticks out by
/// less than this still counts as inside.
pub const EPS: f64 = 1e-6;

/// `floor(x / step)` as a non-negative count, tolerant to floating point noise.
/// Returns 0 for non-positive or non-finite input.
#[inline]
pub fn fit(x: f64, step: f64) -> u32 {
    if !(x.is_finite() && step.is_finite()) || step <= 0.0 || x <= 0.0 {
        return 0;
    }
    let v = (x / step + 1e-9).floor();
    if v <= 0.0 {
        0
    } else if v >= u32::MAX as f64 {
        u32::MAX
    } else {
        v as u32
    }
}

/// Round to `d` decimals (for presentation only; never feed rounded values back into geometry).
#[inline]
pub fn round_to(x: f64, d: i32) -> f64 {
    if !x.is_finite() {
        return 0.0;
    }
    let p = 10f64.powi(d);
    (x * p).round() / p
}

#[inline]
pub fn r1(x: f64) -> f64 {
    round_to(x, 1)
}

#[inline]
pub fn r2(x: f64) -> f64 {
    round_to(x, 2)
}

#[inline]
pub fn r3(x: f64) -> f64 {
    round_to(x, 3)
}

/// Percentage `num / den * 100`, 0 when the denominator is not positive.
#[inline]
pub fn pct(num: f64, den: f64) -> f64 {
    if den > 0.0 && num.is_finite() && den.is_finite() {
        num / den * 100.0
    } else {
        0.0
    }
}

/// `true` when `x` is a usable positive finite size.
#[inline]
pub fn pos(x: f64) -> bool {
    x.is_finite() && x > 0.0
}

/// Formats a number the Dutch way for UI texts: `1.234` -> "1,2" with one decimal when needed,
/// integers without decimals.
pub fn nl_num(x: f64) -> String {
    if (x - x.round()).abs() < 0.05 {
        format!("{}", x.round() as i64)
    } else {
        format!("{:.1}", x).replace('.', ",")
    }
}

/// English number formatting for UI texts.
pub fn en_num(x: f64) -> String {
    if (x - x.round()).abs() < 0.05 {
        format!("{}", x.round() as i64)
    } else {
        format!("{:.1}", x)
    }
}

/// Integer formatting with thousands separator (Dutch: dot).
pub fn nl_int(x: u64) -> String {
    group(x, '.')
}

/// Integer formatting with thousands separator (English: comma).
pub fn en_int(x: u64) -> String {
    group(x, ',')
}

fn group(x: u64, sep: char) -> String {
    let s = x.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    let n = s.len();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (n - i) % 3 == 0 {
            out.push(sep);
        }
        out.push(c);
    }
    out
}

/// Normalises a preset name: lowercase, without spaces, dashes, underscores, dots, quotes.
pub fn norm_name(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(c, ' ' | '-' | '_' | '.' | '\'' | '"' | '/'))
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Stable key for caching float inputs (0.001 mm resolution).
#[inline]
pub fn key(x: f64) -> i64 {
    if x.is_finite() {
        (x * 1000.0).round() as i64
    } else {
        i64::MIN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_is_tolerant() {
        assert_eq!(fit(1200.0, 400.0), 3);
        assert_eq!(fit(1_199.999_999_9, 400.0), 3);
        assert_eq!(fit(-1.0, 3.0), 0);
        assert_eq!(fit(f64::NAN, 3.0), 0);
        assert_eq!(fit(10.0, 0.0), 0);
    }

    #[test]
    fn grouping() {
        assert_eq!(nl_int(1234567), "1.234.567");
        assert_eq!(en_int(1000), "1,000");
        assert_eq!(nl_int(12), "12");
        assert_eq!(nl_num(2.5), "2,5");
        assert_eq!(nl_num(3.0), "3");
    }
}
