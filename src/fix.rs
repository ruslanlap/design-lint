use crate::report::Diagnostic;

/// Applies every non-overlapping fix to `source`. Returns the new text and the
/// number of fixes applied. A fix whose expected `original` text no longer
/// matches the file (e.g. because of escape sequences) is skipped.
pub fn apply(source: &str, diagnostics: &[Diagnostic]) -> (String, usize) {
    let mut fixes: Vec<_> = diagnostics.iter().filter_map(|d| d.fix.as_ref()).collect();
    fixes.sort_by_key(|f| (f.start, f.end));

    let mut out = String::with_capacity(source.len());
    let mut cursor = 0;
    let mut applied = 0;
    for fix in fixes {
        if fix.start < cursor || source.get(fix.start..fix.end) != Some(fix.original.as_str()) {
            continue;
        }
        out.push_str(&source[cursor..fix.start]);
        out.push_str(&fix.replacement);
        cursor = fix.end;
        applied += 1;
    }
    out.push_str(&source[cursor..]);
    (out, applied)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::Fix;
    use std::path::PathBuf;

    fn diag(start: usize, end: usize, original: &str, replacement: &str) -> Diagnostic {
        Diagnostic::new(
            PathBuf::from("a"),
            1,
            1,
            "raw-colors",
            String::new(),
            String::new(),
        )
        .with_fix(Some(Fix {
            start,
            end,
            original: original.into(),
            replacement: replacement.into(),
        }))
    }

    #[test]
    fn applies_multiple_fixes() {
        let src = "a #111 b #222 c";
        let d = [diag(2, 6, "#111", "X"), diag(9, 13, "#222", "YY")];
        assert_eq!(apply(src, &d), ("a X b YY c".to_string(), 2));
    }

    #[test]
    fn skips_stale_and_overlapping_fixes() {
        let src = "a #111 b";
        let d = [
            diag(2, 6, "#999", "X"),  // text differs
            diag(2, 6, "#111", "OK"), // applies
            diag(4, 6, "11", "BAD"),  // overlaps previous
        ];
        assert_eq!(apply(src, &d), ("a OK b".to_string(), 1));
    }
}
