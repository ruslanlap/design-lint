use clap::ValueEnum;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// A mechanical text replacement that resolves a diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    pub start: usize,
    pub end: usize,
    /// Text expected at `start..end`; the fix is skipped if the file differs.
    pub original: String,
    pub replacement: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub file: PathBuf,
    pub line: usize,
    pub column: usize,
    pub rule: &'static str,
    pub message: String,
    pub help: String,
    pub fix: Option<Fix>,
}

impl Diagnostic {
    pub fn new(
        file: PathBuf,
        line: usize,
        column: usize,
        rule: &'static str,
        message: String,
        help: String,
    ) -> Self {
        Self {
            file,
            line,
            column,
            rule,
            message,
            help,
            fix: None,
        }
    }

    pub fn with_fix(mut self, fix: Option<Fix>) -> Self {
        self.fix = fix;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    /// Human-readable `file:line:col [rule] message`
    Text,
    /// Array of diagnostics as JSON
    Json,
    /// SARIF 2.1.0 (GitHub code scanning)
    Sarif,
    /// GitHub Actions workflow commands (inline PR annotations)
    Github,
}

pub fn render(format: Format, diagnostics: &[Diagnostic]) -> String {
    match format {
        Format::Text => render_text(diagnostics),
        Format::Json => to_pretty(&render_json(diagnostics)),
        Format::Sarif => to_pretty(&render_sarif(diagnostics)),
        Format::Github => render_github(diagnostics),
    }
}

fn to_pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).expect("JSON values are always serializable")
}

/// Forward slashes and no leading `./`, as required for SARIF URIs.
fn uri(path: &Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    s.strip_prefix("./").unwrap_or(&s).to_string()
}

fn render_text(diagnostics: &[Diagnostic]) -> String {
    let mut out = String::new();
    for d in diagnostics {
        out.push_str(&format!(
            "{}:{}:{} [{}] {}\n",
            d.file.display(),
            d.line,
            d.column,
            d.rule,
            d.message
        ));
        if !d.help.is_empty() {
            out.push_str(&format!("  help: {}\n", d.help));
        }
    }
    out
}

fn render_json(diagnostics: &[Diagnostic]) -> Value {
    Value::Array(
        diagnostics
            .iter()
            .map(|d| {
                json!({
                    "file": uri(&d.file),
                    "line": d.line,
                    "column": d.column,
                    "rule": d.rule,
                    "message": d.message,
                    "help": d.help,
                    "fixable": d.fix.is_some(),
                })
            })
            .collect(),
    )
}

const RULES: [(&str, &str); 6] = [
    ("raw-colors", "Hardcoded colors instead of design tokens"),
    ("one-off-values", "Arbitrary one-off utility values"),
    (
        "raw-html",
        "Raw HTML element instead of a design system component",
    ),
    ("component-limits", "Component usage limit exceeded"),
    ("forbidden-imports", "Import of a forbidden package"),
    ("no-inline-style", "Inline style attribute"),
];

fn render_sarif(diagnostics: &[Diagnostic]) -> Value {
    let rules: Vec<Value> = RULES
        .iter()
        .map(|(id, desc)| json!({ "id": id, "shortDescription": { "text": desc } }))
        .collect();
    let results: Vec<Value> = diagnostics
        .iter()
        .map(|d| {
            let text = if d.help.is_empty() {
                d.message.clone()
            } else {
                format!("{} {}", d.message, d.help)
            };
            json!({
                "ruleId": d.rule,
                "level": "warning",
                "message": { "text": text },
                "locations": [{
                    "physicalLocation": {
                        "artifactLocation": { "uri": uri(&d.file) },
                        "region": { "startLine": d.line, "startColumn": d.column }
                    }
                }]
            })
        })
        .collect();
    json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": { "driver": {
                "name": "design-lint",
                "version": env!("CARGO_PKG_VERSION"),
                "informationUri": env!("CARGO_PKG_REPOSITORY"),
                "rules": rules
            }},
            "results": results
        }]
    })
}

/// Escapes per the GitHub workflow-command spec.
fn escape(s: &str, property: bool) -> String {
    let mut out = s
        .replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A");
    if property {
        out = out.replace(':', "%3A").replace(',', "%2C");
    }
    out
}

fn render_github(diagnostics: &[Diagnostic]) -> String {
    let mut out = String::new();
    for d in diagnostics {
        let msg = if d.help.is_empty() {
            d.message.clone()
        } else {
            format!("{} {}", d.message, d.help)
        };
        out.push_str(&format!(
            "::error file={},line={},col={},title={}::{}\n",
            escape(&uri(&d.file), true),
            d.line,
            d.column,
            escape(&format!("design-lint ({})", d.rule), true),
            escape(&msg, false)
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Diagnostic> {
        vec![Diagnostic {
            file: PathBuf::from("./src/App.tsx"),
            line: 3,
            column: 7,
            rule: "raw-html",
            message: "Raw HTML element <button> should not be used directly".into(),
            help: "Use <Button>.".into(),
            fix: None,
        }]
    }

    #[test]
    fn text_format() {
        let out = render(Format::Text, &sample());
        assert!(out.starts_with("./src/App.tsx:3:7 [raw-html] Raw HTML"));
        assert!(out.contains("\n  help: Use <Button>.\n"));
    }

    #[test]
    fn json_format() {
        let v: Value = serde_json::from_str(&render(Format::Json, &sample())).unwrap();
        assert_eq!(v[0]["file"], "src/App.tsx");
        assert_eq!(v[0]["line"], 3);
        assert_eq!(v[0]["rule"], "raw-html");
    }

    #[test]
    fn sarif_format() {
        let v: Value = serde_json::from_str(&render(Format::Sarif, &sample())).unwrap();
        assert_eq!(v["version"], "2.1.0");
        let r = &v["runs"][0]["results"][0];
        assert_eq!(r["ruleId"], "raw-html");
        let loc = &r["locations"][0]["physicalLocation"];
        assert_eq!(loc["artifactLocation"]["uri"], "src/App.tsx");
        assert_eq!(loc["region"]["startColumn"], 7);
    }

    #[test]
    fn github_format_escapes() {
        let mut d = sample();
        d[0].message = "100%\nbad".into();
        let out = render(Format::Github, &d);
        assert!(
            out.starts_with("::error file=src/App.tsx,line=3,col=7,title=design-lint (raw-html)::")
        );
        assert!(out.contains("100%25%0Abad"));
    }

    #[test]
    fn empty_sarif_is_valid() {
        let v: Value = serde_json::from_str(&render(Format::Sarif, &[])).unwrap();
        assert_eq!(v["runs"][0]["results"].as_array().unwrap().len(), 0);
        assert_eq!(render(Format::Json, &[]).trim(), "[]");
    }
}
