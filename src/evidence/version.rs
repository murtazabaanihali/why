//! Small shared grammar for untrusted pin values and path components.

/// A version prefix, not a number found somewhere in an arbitrary string.
pub(super) fn numeric(value: &str) -> Option<&str> {
    let value = value.strip_prefix('v').unwrap_or(value);
    let mut parts = value.split('.');
    for part in parts.by_ref().take(3) {
        if !(1..=5).contains(&part.len())
            || (part.starts_with('0') && part.len() > 1)
            || !part.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
    }
    parts.next().is_none().then_some(value)
}

fn prefix(value: &str) -> Option<&str> {
    if let Some((base, "x" | "X" | "*")) = value.rsplit_once('.') {
        return numeric(base).filter(|v| v.matches('.').count() < 2);
    }
    numeric(value)
}

/// Recognize a limited constraint grammar for display. Never pass through
/// arbitrary manifest strings, URLs, plugin names, or shell expressions.
pub(super) fn constraint(value: &str) -> bool {
    const OPS: &[&str] = &[">=", "<=", "==", "!=", "~=", "^", "~", ">", "<", "="];
    value.len() <= 64
        && value.split("||").all(|branch| {
            let mut first = true;
            for group in branch.split(',') {
                let mut rest = group.trim_matches(' ');
                loop {
                    if let Some(number) = OPS.iter().find_map(|op| rest.strip_prefix(op)) {
                        rest = number.trim_start_matches(' ');
                    } else if !first {
                        return false;
                    }
                    let (term, next) = rest.split_once(' ').unwrap_or((rest, ""));
                    if prefix(term).is_none() {
                        return false;
                    }
                    first = false;
                    rest = next.trim_start_matches(' ');
                    if rest.is_empty() {
                        break;
                    }
                }
            }
            true
        })
}

/// `None` means a symbolic channel, a complex range, or too little evidence.
/// The observed version may itself be partial, e.g. `python3.12`.
pub fn matches(wanted: &str, version: &str) -> Option<bool> {
    let version = numeric(version)?;
    let minimum = wanted.strip_prefix(">=");
    let required = if let Some(min) = minimum {
        numeric(min.trim_start_matches(' '))?
    } else {
        prefix(wanted)?
    };
    let mut observed = version.split('.');
    for part in required.split('.') {
        let actual = observed.next()?;
        if actual != part {
            return Some(minimum.is_some() && actual.parse::<u32>().ok()? > part.parse().ok()?);
        }
    }
    Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparisons_use_whole_components_and_require_enough_evidence() {
        for (wanted, observed, result) in [
            ("v20", "20.10.1", Some(true)),
            ("20.10.0", "v20.10.0", Some(true)),
            ("20.1", "20.10.1", Some(false)),
            ("3.12.x", "3.12.2", Some(true)),
            ("1.2.*", "1.3.0", Some(false)),
            ("3.12.2", "3.12", None),
            ("3.12.2", "3.11", Some(false)),
            (">=1.9", "1.10.2", Some(true)),
            (">= 18", "20.1.1", Some(true)),
            (">=1.22", "1.21.9", Some(false)),
            (">=1.22", "1.22.1", Some(true)),
            ("stable", "1.82.0", None),
            ("lts/*", "22.0.0", None),
            ("^18 || >=20", "20.1.2", None),
            ("3", "3.11.0-rc1", None),
            ("3", "", None),
            ("1.2.3.4", "1.2.3", None),
        ] {
            assert_eq!(matches(wanted, observed), result, "{wanted} vs {observed}");
        }
    }

    #[test]
    fn constraints_are_bounded_and_do_not_admit_text() {
        for ok in [
            "v20.5",
            "^18.0.0 || >=20",
            ">= 18 < 21",
            ">=3.11,<4",
            ">=18 <21",
            "~1.4",
        ] {
            assert!(constraint(ok), "{ok}");
        }
        for bad in [
            "",
            "3.01",
            "1..2",
            "3.4.5.6",
            "3.x.*",
            "123456",
            "v",
            "^",
            "1 ||",
            "1,",
            "1234 5678 9012 3456",
            "1\n2",
            "$SECRET",
            "1.2.3+private",
            "3.2\x1b[0m",
            "http://example.org",
        ] {
            assert!(!constraint(bad), "{bad}");
        }
        assert!(!constraint(&"1 ".repeat(40)));
    }
}
