use crate::config::Config;
use crate::report::Diagnostic;
use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Expression, JSXAttributeItem, JSXAttributeName, JSXAttributeValue, JSXElement,
    JSXElementName, JSXExpression, JSXOpeningElement, StringLiteral, TemplateLiteral,
};
use oxc_ast_visit::{Visit, walk};
use oxc_parser::Parser;
use oxc_span::SourceType;
use regex::Regex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

fn hex_color_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)#(?:[0-9a-f]{3}|[0-9a-f]{4}|[0-9a-f]{6}|[0-9a-f]{8})\b").unwrap()
    })
}

fn func_color_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\b(?:rgba?|hsla?)\s*\([^)]+\)").unwrap())
}

fn one_off_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\b[a-z0-9:-]+-\[\s*-?\d+(?:\.\d+)?(?:px|rem|em|vh|vw|%|ch|vmin|vmax)\s*\]")
            .unwrap()
    })
}

fn offset_to_line_col(source: &str, offset: usize) -> (usize, usize) {
    let clamped = offset.min(source.len());
    let prefix = &source[..clamped];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
    let last_nl = prefix.rfind('\n').map(|i| i + 1).unwrap_or(0);
    let col = prefix[last_nl..].chars().count() + 1;
    (line, col)
}

pub fn check_file(path: &Path, source: &str, config: &Config) -> Vec<Diagnostic> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    match ext.as_str() {
        "tsx" | "jsx" | "ts" | "js" => check_js_file(path, source, config),
        "css" | "scss" => check_css_file(path, source, config),
        _ => Vec::new(),
    }
}

fn check_css_file(path: &Path, source: &str, config: &Config) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    if !config.rules.raw_colors.enabled {
        return diagnostics;
    }

    if !config.rules.raw_colors.allow_hex {
        for m in hex_color_re().find_iter(source) {
            let (line, column) = offset_to_line_col(source, m.start());
            diagnostics.push(Diagnostic {
                file: path.to_path_buf(),
                line,
                column,
                rule: "raw-colors",
                message: format!("Raw hex color '{}' found in stylesheet", m.as_str()),
                help: "Use a design system color token (CSS variable) instead.".to_string(),
            });
        }
    }

    for m in func_color_re().find_iter(source) {
        let (line, column) = offset_to_line_col(source, m.start());
        diagnostics.push(Diagnostic {
            file: path.to_path_buf(),
            line,
            column,
            rule: "raw-colors",
            message: format!("Raw color function '{}' found in stylesheet", m.as_str()),
            help: "Use a design system color token (CSS variable) instead.".to_string(),
        });
    }

    diagnostics
}

fn check_js_file(path: &Path, source: &str, config: &Config) -> Vec<Diagnostic> {
    let allocator = Allocator::default();
    let source_type = SourceType::from_path(path).unwrap_or_else(|_| SourceType::tsx());
    let ret = Parser::new(&allocator, source, source_type).parse();

    let mut visitor = JsxLinter {
        file: path.to_path_buf(),
        source,
        config,
        diagnostics: Vec::new(),
        in_class_attr: false,
        scope_counts: vec![HashMap::new()],
    };

    visitor.visit_program(&ret.program);
    visitor.diagnostics
}

struct JsxLinter<'a> {
    file: PathBuf,
    source: &'a str,
    config: &'a Config,
    diagnostics: Vec<Diagnostic>,
    in_class_attr: bool,
    scope_counts: Vec<HashMap<usize, usize>>,
}

impl<'a> JsxLinter<'a> {
    fn check_raw_colors_in_text(&mut self, text: &str, base_offset: usize) {
        if !self.config.rules.raw_colors.enabled {
            return;
        }
        if !self.config.rules.raw_colors.allow_hex {
            for m in hex_color_re().find_iter(text) {
                let (line, column) = offset_to_line_col(self.source, base_offset + m.start());
                self.diagnostics.push(Diagnostic {
                    file: self.file.clone(),
                    line,
                    column,
                    rule: "raw-colors",
                    message: format!("Raw hex color '{}' is not allowed", m.as_str()),
                    help: "Replace with a design system color token.".to_string(),
                });
            }
        }
        for m in func_color_re().find_iter(text) {
            let (line, column) = offset_to_line_col(self.source, base_offset + m.start());
            self.diagnostics.push(Diagnostic {
                file: self.file.clone(),
                line,
                column,
                rule: "raw-colors",
                message: format!("Raw color function '{}' is not allowed", m.as_str()),
                help: "Replace with a design system color token.".to_string(),
            });
        }
    }

    fn check_one_off_values_in_text(&mut self, text: &str, base_offset: usize) {
        let rule = &self.config.rules.one_off_values;
        if !rule.enabled || rule.allow_arbitrary {
            return;
        }
        for m in one_off_re().find_iter(text) {
            let token = m.as_str();
            if rule.allowlist.iter().any(|allowed| allowed == token) {
                continue;
            }
            let (line, column) = offset_to_line_col(self.source, base_offset + m.start());
            self.diagnostics.push(Diagnostic {
                file: self.file.clone(),
                line,
                column,
                rule: "one-off-values",
                message: format!("Arbitrary one-off value '{}' is not allowed", token),
                help: "Use a standard design system spacing/sizing scale token.".to_string(),
            });
        }
    }

    fn check_component_limits(&mut self, opening: &JSXOpeningElement<'_>) {
        if !self.config.rules.component_limits.enabled {
            return;
        }
        let comp_name = match &opening.name {
            JSXElementName::Identifier(ident) => ident.name.as_str(),
            JSXElementName::IdentifierReference(ident) => ident.name.as_str(),
            _ => return,
        };

        for (idx, limit) in self.config.rules.component_limits.limits.iter().enumerate() {
            if limit.component != comp_name {
                continue;
            }
            let matched = opening.attributes.iter().any(|attr| {
                let JSXAttributeItem::Attribute(a) = attr else {
                    return false;
                };
                let JSXAttributeName::Identifier(attr_ident) = &a.name else {
                    return false;
                };
                if attr_ident.name.as_str() != limit.prop_name {
                    return false;
                }
                match &a.value {
                    Some(JSXAttributeValue::StringLiteral(s)) => {
                        s.value.as_str() == Some(limit.prop_value.as_str())
                    }
                    Some(JSXAttributeValue::ExpressionContainer(ec)) => match &ec.expression {
                        JSXExpression::StringLiteral(s) => {
                            s.value.as_str() == Some(limit.prop_value.as_str())
                        }
                        _ => false,
                    },
                    _ => false,
                }
            });

            if matched {
                if let Some(current_scope) = self.scope_counts.last_mut() {
                    let count = current_scope.entry(idx).or_insert(0);
                    *count += 1;
                    if *count > limit.max_per_component {
                        let (line, column) =
                            offset_to_line_col(self.source, opening.span.start as usize);
                        self.diagnostics.push(Diagnostic {
                            file: self.file.clone(),
                            line,
                            column,
                            rule: "component-limits",
                            message: format!(
                                "Exceeded limit for <{} {}=\"{}\"> (found {}, max {})",
                                limit.component,
                                limit.prop_name,
                                limit.prop_value,
                                *count,
                                limit.max_per_component
                            ),
                            help: format!(
                                "Use at most {} <{} {}=\"{}\"> per component scope.",
                                limit.max_per_component,
                                limit.component,
                                limit.prop_name,
                                limit.prop_value
                            ),
                        });
                    }
                }
            }
        }
    }
}

impl<'a> Visit<'a> for JsxLinter<'a> {
    fn visit_function(&mut self, it: &oxc_ast::ast::Function<'a>, flags: oxc_syntax::scope::ScopeFlags) {
        self.scope_counts.push(HashMap::new());
        walk::walk_function(self, it, flags);
        self.scope_counts.pop();
    }

    fn visit_arrow_function_expression(&mut self, it: &oxc_ast::ast::ArrowFunctionExpression<'a>) {
        self.scope_counts.push(HashMap::new());
        walk::walk_arrow_function_expression(self, it);
        self.scope_counts.pop();
    }

    fn visit_jsx_element(&mut self, it: &JSXElement<'a>) {
        walk::walk_jsx_element(self, it);
    }

    fn visit_jsx_opening_element(&mut self, it: &JSXOpeningElement<'a>) {
        if self.config.rules.raw_html.enabled {
            if let JSXElementName::Identifier(ident) = &it.name {
                let tag = ident.name.as_str();
                if let Some(replacement) = self.config.rules.raw_html.replacements.get(tag) {
                    let (line, column) = offset_to_line_col(self.source, it.span.start as usize);
                    self.diagnostics.push(Diagnostic {
                        file: self.file.clone(),
                        line,
                        column,
                        rule: "raw-html",
                        message: format!(
                            "Raw HTML element <{}> should not be used directly",
                            tag
                        ),
                        help: format!(
                            "Use the design system component <{}> instead.",
                            replacement
                        ),
                    });
                }
            }
        }

        self.check_component_limits(it);
        walk::walk_jsx_opening_element(self, it);
    }

    fn visit_jsx_attribute(&mut self, it: &oxc_ast::ast::JSXAttribute<'a>) {
        let is_class = matches!(
            &it.name,
            JSXAttributeName::Identifier(ident)
                if ident.name.as_str() == "className" || ident.name.as_str() == "class"
        );
        let prev = self.in_class_attr;
        if is_class {
            self.in_class_attr = true;
        }
        walk::walk_jsx_attribute(self, it);
        self.in_class_attr = prev;
    }

    fn visit_string_literal(&mut self, it: &StringLiteral<'a>) {
        if let Some(text) = it.value.as_str() {
            let offset = (it.span.start as usize).saturating_add(1);
            self.check_raw_colors_in_text(text, offset);
            if self.in_class_attr {
                self.check_one_off_values_in_text(text, offset);
            }
        }
        walk::walk_string_literal(self, it);
    }

    fn visit_template_literal(&mut self, it: &TemplateLiteral<'a>) {
        for quasi in &it.quasis {
            let text = quasi.value.raw.as_str();
            let offset = quasi.span.start as usize;
            self.check_raw_colors_in_text(text, offset);
            if self.in_class_attr {
                self.check_one_off_values_in_text(text, offset);
            }
        }
        for expr in &it.expressions {
            if let Expression::StringLiteral(s) = expr {
                if let Some(text) = s.value.as_str() {
                    let offset = (s.span.start as usize).saturating_add(1);
                    if self.in_class_attr {
                        self.check_one_off_values_in_text(text, offset);
                    }
                }
            }
        }
        walk::walk_template_literal(self, it);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_raw_html_elements() {
        let config = Config::default();
        let src = r#"export function Page() { return <button>Click</button>; }"#;
        let diags = check_file(Path::new("Page.tsx"), src, &config);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].rule, "raw-html");
        assert!(diags[0].help.contains("<Button>"));
    }

    #[test]
    fn detects_one_off_tailwind_values() {
        let config = Config::default();
        let src = r#"export function Card() { return <div className="p-[13px] mt-4">Hi</div>; }"#;
        let diags = check_file(Path::new("Card.tsx"), src, &config);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].rule, "one-off-values");
        assert!(diags[0].message.contains("p-[13px]"));
    }

    #[test]
    fn detects_raw_colors_in_tsx_and_css() {
        let config = Config::default();
        let tsx = r##"export const Box = () => <div style={{ color: "#21201c", background: "rgb(10, 20, 30)" }} />;"##;
        let diags = check_file(Path::new("Box.tsx"), tsx, &config);
        assert_eq!(diags.len(), 2);
        assert!(diags.iter().all(|d| d.rule == "raw-colors"));

        let css = ".card { color: #ff00aa; border-color: hsl(120, 100%, 50%); }";
        let css_diags = check_file(Path::new("styles.css"), css, &config);
        assert_eq!(css_diags.len(), 2);
        assert!(css_diags.iter().all(|d| d.rule == "raw-colors"));
    }

    #[test]
    fn detects_component_limit_violations() {
        let config = Config::default();
        let src = r#"
            export function Form() {
                return (
                    <div>
                        <Button variant="primary">Save</Button>
                        <Button variant="primary">Submit</Button>
                    </div>
                );
            }
        "#;
        let diags = check_file(Path::new("Form.tsx"), src, &config);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].rule, "component-limits");
    }
}
