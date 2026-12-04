//! Inline suppression comments.
//!
//! ```text
//! // design-lint-disable-next-line raw-colors, one-off-values -- legacy page
//! /* design-lint-disable-line */
//! // design-lint-disable raw-html
//! ...
//! // design-lint-enable raw-html
//! ```
//!
//! With no rule names a directive applies to every rule. Everything after a
//! `--` is a free-form description and is ignored. A `design-lint-disable`
//! without a matching `design-lint-enable` lasts until the end of the file.

use crate::report::Diagnostic;
use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;

const ALL: &str = "*";

fn directive_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"design-lint-(disable-next-line|disable-line|disable|enable)((?:[ \t,]+[a-z][a-z-]*)*)",
        )
        .unwrap()
    })
}

/// Inclusive line range during which `rule` (or every rule, for `*`) is silenced.
struct Range {
    from: usize,
    to: usize,
    rule: String,
}

fn rules_of(list: &str) -> Vec<String> {
    let rules: Vec<String> = list
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect();
    if rules.is_empty() {
        vec![ALL.to_string()]
    } else {
        rules
    }
}

fn collect_ranges(source: &str) -> Vec<Range> {
    let mut ranges = Vec::new();
    // rule -> first line of the currently open `design-lint-disable` block
    let mut open: HashMap<String, usize> = HashMap::new();

    for (idx, text) in source.lines().enumerate() {
        let line = idx + 1;
        for caps in directive_re().captures_iter(text) {
            let rules = rules_of(&caps[2]);
            match &caps[1] {
                "disable-next-line" => ranges.extend(rules.into_iter().map(|rule| Range {
                    from: line + 1,
                    to: line + 1,
                    rule,
                })),
                "disable-line" => ranges.extend(rules.into_iter().map(|rule| Range {
                    from: line,
                    to: line,
                    rule,
                })),
                "disable" => {
                    for rule in rules {
                        open.entry(rule).or_insert(line);
                    }
                }
                _ => {
                    // `enable` with no rule names closes every open block.
                    let targets: Vec<String> = if rules == [ALL] {
                        open.keys().cloned().collect()
                    } else {
                        rules
                    };
                    for rule in targets {
                        if let Some(from) = open.remove(&rule) {
                            ranges.push(Range {
                                from,
                                to: line,
                                rule,
                            });
                        }
                    }
                }
            }
        }
    }
    ranges.extend(open.into_iter().map(|(rule, from)| Range {
        from,
        to: usize::MAX,
        rule,
    }));
    ranges
}

/// Drops diagnostics silenced by inline directives.
pub fn filter(source: &str, diagnostics: Vec<Diagnostic>) -> Vec<Diagnostic> {
    if diagnostics.is_empty() || !source.contains("design-lint-") {
        return diagnostics;
    }
    let ranges = collect_ranges(source);
    diagnostics
        .into_iter()
        .filter(|d| {
            !ranges
                .iter()
                .any(|r| (r.from..=r.to).contains(&d.line) && (r.rule == ALL || r.rule == d.rule))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::config::Config;

    fn run(src: &str) -> Vec<(usize, &'static str)> {
        crate::checker::check_file(std::path::Path::new("a.tsx"), src, &Config::default())
            .iter()
            .map(|d| (d.line, d.rule))
            .collect()
    }

    #[test]
    fn next_line_silences_only_next_line() {
        let src = "// design-lint-disable-next-line\nconst a = <button/>;\nconst b = <button/>;";
        assert_eq!(run(src), vec![(3, "raw-html")]);
    }

    #[test]
    fn same_line_and_block_comment_forms() {
        let src =
            "const a = <button/>; /* design-lint-disable-line raw-html */\nconst b = <button/>;";
        assert_eq!(run(src), vec![(2, "raw-html")]);
    }

    #[test]
    fn rule_list_only_affects_named_rules() {
        let src = "// design-lint-disable-next-line raw-colors -- legacy\nconst a = <button style={{ color: \"#fff\" }}/>;";
        assert_eq!(run(src), vec![(2, "raw-html")]);
    }

    #[test]
    fn block_disable_until_enable() {
        let src = "// design-lint-disable raw-html\n<button/>;\n// design-lint-enable raw-html\n<button/>;";
        assert_eq!(run(src), vec![(4, "raw-html")]);
    }

    #[test]
    fn unclosed_block_lasts_to_end_of_file() {
        let src = "// design-lint-disable\n<button/>;\n<input/>;";
        assert!(run(src).is_empty());
    }

    #[test]
    fn works_in_css() {
        let css = "/* design-lint-disable-next-line */\na{color:#fff}\nb{color:#000}";
        let d = crate::checker::check_file(std::path::Path::new("s.css"), css, &Config::default());
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].line, 3);
    }
}
