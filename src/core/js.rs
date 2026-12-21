//! Helpers that reproduce the JavaScript semantics the Electron app relied on.

use std::path::{Path, PathBuf};

use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use serde_json::Value;

/// JS `WhiteSpace` plus `LineTerminator` (not the same set as `char::is_whitespace`).
fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

/// `parseInt(s, 10)` on a string.
fn parse_int_str(s: &str) -> Option<i64> {
    let s = s.trim_start_matches(is_js_space);
    let (neg, rest) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let end = rest.bytes().take_while(u8::is_ascii_digit).count();
    if end == 0 {
        return None;
    }
    // Digit runs too long for i64 saturate (JS would give an imprecise double).
    let n = rest[..end].parse::<i64>().unwrap_or(i64::MAX);
    Some(if neg { -n } else { n })
}

/// `Number.parseInt(v, 10)`: strings parse their leading integer; numbers go through
/// `String(n)` first (so `1e21` is `"1e+21"` and parses as 1); anything else is NaN (`None`).
pub fn parse_int(v: &Value) -> Option<i64> {
    match v {
        Value::String(s) => parse_int_str(s),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                return Some(i);
            }
            if let Some(u) = n.as_u64() {
                return Some(i64::try_from(u).unwrap_or(i64::MAX));
            }
            let f = n.as_f64()?;
            if !f.is_finite() {
                return None;
            }
            let a = f.abs();
            let n = if a != 0.0 && !(1e-6..1e21).contains(&a) {
                // JS prints these in exponent form ("1.5e-7", "1e+21"): only the first digit counts.
                let lead = format!("{a:e}")
                    .bytes()
                    .next()
                    .map_or(0, |b| i64::from(b - b'0'));
                if f < 0.0 { -lead } else { lead }
            } else {
                f.trunc() as i64
            };
            Some(n)
        }
        _ => None,
    }
}

/// `Boolean(v)`.
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_none_or(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// `Number.prototype.toFixed`: rounds the exact binary value, and an exact tie goes up
/// (`format!` rounds ties to even).
pub fn to_fixed(x: f64, digits: usize) -> String {
    if !x.is_finite() {
        return if x.is_nan() {
            "NaN".into()
        } else if x < 0.0 {
            "-Infinity".into()
        } else {
            "Infinity".into()
        };
    }
    let neg = x < 0.0;
    // 1100 decimals is enough for the exact expansion of any f64.
    let exact = format!("{:.1100}", x.abs());
    let (int_part, frac) = exact.split_once('.').unwrap_or((&exact, ""));
    let round_up = frac.as_bytes().get(digits).is_some_and(|&b| b >= b'5');
    let mut ds: Vec<u8> = int_part.bytes().chain(frac.bytes().take(digits)).collect();
    if round_up {
        let mut i = ds.len();
        loop {
            if i == 0 {
                ds.insert(0, b'1');
                break;
            }
            i -= 1;
            if ds[i] == b'9' {
                ds[i] = b'0';
            } else {
                ds[i] += 1;
                break;
            }
        }
    }
    let int_len = ds.len() - digits;
    let mut out = String::with_capacity(ds.len() + 2);
    if neg {
        out.push('-');
    }
    out.push_str(std::str::from_utf8(&ds[..int_len]).unwrap_or("0"));
    if digits > 0 {
        out.push('.');
        out.push_str(std::str::from_utf8(&ds[int_len..]).unwrap_or(""));
    }
    out
}

/// Node `path.resolve(cwd, raw)`: join onto `cwd` when relative, then lexically drop `.`,
/// resolve `..`, and collapse repeated and trailing slashes. `raw` is not trimmed.
pub fn resolve_path(raw: &str, cwd: &Path) -> PathBuf {
    let mut parts: Vec<String> = Vec::new();
    let cwd_s = cwd.to_string_lossy();
    let joined = if raw.starts_with('/') {
        vec![raw]
    } else {
        vec![&*cwd_s, raw]
    };
    for chunk in joined {
        for seg in chunk.split('/') {
            match seg {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                s => parts.push(s.to_string()),
            }
        }
    }
    PathBuf::from(format!("/{}", parts.join("/")))
}

/// What Node's `pathToFileURL` leaves unescaped in a path: `!$&'()*+,-./0-9:;=@A-Za-z_`.
const FILE_URL_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}')
    .add(b'~');

/// Node `pathToFileURL(p).href` for an absolute POSIX path.
pub fn file_url(p: &Path) -> String {
    format!(
        "file://{}",
        utf8_percent_encode(&p.to_string_lossy(), FILE_URL_SET)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_int_matches_js() {
        use serde_json::json;
        let p = |v| parse_int(&v);
        assert_eq!(p(json!("45")), Some(45));
        assert_eq!(p(json!("45abc")), Some(45));
        assert_eq!(p(json!(45.9)), Some(45));
        assert_eq!(p(json!(" 12")), Some(12));
        assert_eq!(p(json!("0x10")), Some(0));
        assert_eq!(p(json!("1e3")), Some(1));
        assert_eq!(p(json!(1e21)), Some(1));
        assert_eq!(p(json!(-3)), Some(-3));
        assert_eq!(p(json!("abc")), None);
        assert_eq!(p(json!(null)), None);
        assert_eq!(p(json!(true)), None);
        // Extras checked against Node.
        assert_eq!(p(json!("-7.9")), Some(-7));
        assert_eq!(p(json!("+5")), Some(5));
        assert_eq!(p(json!("")), None);
        assert_eq!(p(json!("-")), None);
        assert_eq!(p(json!(5e-7)), Some(5));
        assert_eq!(p(json!(-0.5)), Some(0));
        assert_eq!(p(json!("\u{a0}\n 9")), Some(9));
        assert_eq!(p(json!([])), None);
    }

    #[test]
    fn truthy_matches_js() {
        use serde_json::json;
        assert!(truthy(&json!("false")));
        assert!(!truthy(&json!("")));
        assert!(!truthy(&json!(0)));
        assert!(!truthy(&json!(0.0)));
        assert!(truthy(&json!(2)));
        assert!(!truthy(&json!(null)));
        assert!(truthy(&json!({})));
        assert!(truthy(&json!([])));
        assert!(truthy(&json!(true)));
        assert!(!truthy(&json!(false)));
    }

    #[test]
    fn to_fixed_rounds_ties_up() {
        assert_eq!(to_fixed(1.25, 1), "1.3");
        assert_eq!(to_fixed(10.5, 0), "11");
        assert_eq!(to_fixed(1.15, 1), "1.1");
        // Extras checked against Node.
        assert_eq!(to_fixed(0.0, 1), "0.0");
        assert_eq!(to_fixed(-0.0, 1), "0.0");
        assert_eq!(to_fixed(9.95, 1), "9.9");
        assert_eq!(to_fixed(9.96, 1), "10.0");
        assert_eq!(to_fixed(0.5, 0), "1");
        assert_eq!(to_fixed(2.5, 0), "3");
        assert_eq!(to_fixed(-1.25, 1), "-1.3");
        assert_eq!(to_fixed(-0.04, 1), "-0.0");
        assert_eq!(to_fixed(123.0, 0), "123");
    }

    #[test]
    fn resolve_path_like_node() {
        assert_eq!(
            resolve_path("/a/b/../c/", Path::new("/x")),
            PathBuf::from("/a/c")
        );
        assert_eq!(
            resolve_path("rel/d", Path::new("/x")),
            PathBuf::from("/x/rel/d")
        );
        assert_eq!(resolve_path("", Path::new("/x")), PathBuf::from("/x"));
        assert_eq!(
            resolve_path("../../..", Path::new("/x")),
            PathBuf::from("/")
        );
        assert_eq!(
            resolve_path("//a///b/./c", Path::new("/x")),
            PathBuf::from("/a/b/c")
        );
        assert_eq!(
            resolve_path(" sp", Path::new("/x")),
            PathBuf::from("/x/ sp")
        );
    }

    #[test]
    fn file_url_encodes_like_node() {
        assert_eq!(
            file_url(Path::new("/home/a b/x#1.png")),
            "file:///home/a%20b/x%231.png"
        );
        assert_eq!(
            file_url(Path::new("/a^b|c\"d<e>f`g{h}i[j]k\u{e9}\\m%n~o?p'q(r)s!t")),
            "file:///a%5Eb%7Cc%22d%3Ce%3Ef%60g%7Bh%7Di%5Bj%5Dk%C3%A9%5Cm%25n%7Eo%3Fp'q(r)s!t"
        );
    }
}
