use crate::config::Config;
use crate::report::{Diagnostic, Fix};
use crate::suppress;
use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Argument, CallExpression, ExportAllDeclaration, ExportFromDeclaration, Expression,
    ImportDeclaration, ImportExpression, JSXAttributeItem, JSXAttributeName, JSXAttributeValue,
    JSXElement, JSXElementName, JSXExpression, JSXOpeningElement, ObjectPropertyKind,
    StringLiteral, TemplateLiteral,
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

    let diagnostics = match ext.as_str() {
        "tsx" | "jsx" | "ts" | "js" => check_js_file(path, source, config),
        "css" | "scss" => check_css_file(path, source, config),
        _ => Vec::new(),
    };
    suppress::filter(source, diagnostics)
}

/// Case- and whitespace-insensitive form used to compare colors.
fn color_key(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Finds raw colors in `text`, which starts at byte `base` of `source`.
/// Colors listed in `raw_colors.allowlist` are skipped; those with an entry in
/// `raw_colors.tokens` get an auto-fix.
fn raw_color_diagnostics(
    path: &Path,
    source: &str,
    text: &str,
    base: usize,
    config: &Config,
    stylesheet: bool,
) -> Vec<Diagnostic> {
    let rule = &config.rules.raw_colors;
    let mut out = Vec::new();
    if !rule.enabled {
        return out;
    }
    let kinds = [
        ("hex color", hex_color_re(), !rule.allow_hex),
        ("color function", func_color_re(), true),
    ];
    for (kind, re, active) in kinds {
        if !active {
            continue;
        }
        for m in re.find_iter(text) {
            let key = color_key(m.as_str());
            if rule.allowlist.iter().any(|a| color_key(a) == key) {
                continue;
            }
            let start = base + m.start();
            let (line, column) = offset_to_line_col(source, start);
            let token = rule
                .tokens
                .iter()
                .find(|(raw, _)| color_key(raw) == key)
                .map(|(_, replacement)| replacement.clone());
            let (message, mut help) = if stylesheet {
                (
                    format!("Raw {kind} '{}' found in stylesheet", m.as_str()),
                    "Use a design system color token (CSS variable) instead.".to_string(),
                )
            } else {
                (
                    format!("Raw {kind} '{}' is not allowed", m.as_str()),
                    "Replace with a design system color token.".to_string(),
                )
            };
            if let Some(t) = &token {
                help = format!("Replace with {t} (auto-fixable with --fix).");
            }
            out.push(
                Diagnostic::new(
                    path.to_path_buf(),
                    line,
                    column,
                    "raw-colors",
                    message,
                    help,
                )
                .with_fix(token.map(|replacement| Fix {
                    start,
                    end: base + m.end(),
                    original: m.as_str().to_string(),
                    replacement,
                })),
            );
        }
    }
    out
}

/// Blanks out comments (`/* */`, and `//` when `line_comments` is set) and
/// `url(...)` arguments with spaces, keeping newlines and byte offsets intact
/// so that positions computed on the masked text are valid for the original source.
fn mask_css_comments(source: &str, line_comments: bool) -> String {
    let b = source.as_bytes();
    let mut out = b.to_vec();
    let blank = |out: &mut [u8], from: usize, to: usize| {
        for byte in &mut out[from..to] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    };
    let is_ident_byte = |c: u8| c.is_ascii_alphanumeric() || c == b'-' || c == b'_' || c >= 0x80;
    let mut i = 0;
    while i < b.len() {
        // Handle `url(...)` so unquoted URLs like `url(//cdn.example.com/a.png)`
        // or `url(icon.svg#fff)` are never treated as SCSS `//` comments or hex colors.
        if i + 4 <= b.len()
            && b[i..i + 3].eq_ignore_ascii_case(b"url")
            && b[i + 3] == b'('
            && (i == 0 || !is_ident_byte(b[i - 1]))
        {
            i += 4;
            // Skip leading whitespace and block comments before deciding quoted vs unquoted.
            loop {
                while i < b.len() && b[i].is_ascii_whitespace() {
                    i += 1;
                }
                if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'*' {
                    let end = source[i + 2..]
                        .find("*/")
                        .map_or(b.len(), |e| i + 2 + e + 2);
                    blank(&mut out, i, end);
                    i = end;
                } else {
                    break;
                }
            }

            let arg_start = i;
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                i += 1;
                while i < b.len() && b[i] != q && b[i] != b'\n' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                if i < b.len() && b[i] == q {
                    i += 1;
                }
                while i < b.len() && b[i] != b')' {
                    if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                        let end = source[i + 2..]
                            .find("*/")
                            .map_or(b.len(), |e| i + 2 + e + 2);
                        i = end;
                    } else {
                        i += 1;
                    }
                }
                blank(&mut out, arg_start, i);
                if i < b.len() && b[i] == b')' {
                    i += 1;
                }
            } else {
                // Unquoted CSS url token: runs until unescaped `)` or whitespace/newline;
                // `//` inside it is part of the URL, not an SCSS line comment.
                while i < b.len() && b[i] != b')' && b[i] != b'\n' {
                    if b[i] == b'\\' {
                        i = (i + 2).min(b.len());
                    } else {
                        i += 1;
                    }
                }
                blank(&mut out, arg_start, i);
                if i < b.len() && b[i] == b')' {
                    i += 1;
                }
            }
            continue;
        }

        match b[i] {
            q @ (b'"' | b'\'') => {
                i += 1;
                while i < b.len() && b[i] != q && b[i] != b'\n' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                if i < b.len() && b[i] == q {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let end = source[i + 2..]
                    .find("*/")
                    .map_or(b.len(), |e| i + 2 + e + 2);
                blank(&mut out, i, end);
                i = end;
            }
            b'/' if line_comments && b.get(i + 1) == Some(&b'/') => {
                let end = source[i..].find('\n').map_or(b.len(), |e| i + e);
                blank(&mut out, i, end);
                i = end;
            }
            _ => i += 1,
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| source.to_string())
}

fn check_css_file(path: &Path, source: &str, config: &Config) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    if !config.rules.raw_colors.enabled {
        return diagnostics;
    }

    let is_scss = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("scss"));
    let masked = mask_css_comments(source, is_scss);

    diagnostics.extend(raw_color_diagnostics(
        path, source, &masked, 0, config, true,
    ));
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
        fn_depth: 0,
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
    /// Function nesting depth. Only the outermost function opens a counting
    /// scope, so callbacks (e.g. `items.map(() => <Button/>)`) count towards
    /// the component that contains them.
    fn_depth: usize,
}

impl<'a> JsxLinter<'a> {
    fn enter_fn(&mut self) {
        if self.fn_depth == 0 {
            self.scope_counts.push(HashMap::new());
        }
        self.fn_depth += 1;
    }

    fn leave_fn(&mut self) {
        self.fn_depth -= 1;
        if self.fn_depth == 0 {
            self.scope_counts.pop();
        }
    }

    fn check_raw_colors_in_text(&mut self, text: &str, base_offset: usize) {
        let found = raw_color_diagnostics(
            &self.file,
            self.source,
            text,
            base_offset,
            self.config,
            false,
        );
        self.diagnostics.extend(found);
    }

    fn check_forbidden_import(&mut self, module: &str, offset: usize) {
        let rule = &self.config.rules.forbidden_imports;
        if !rule.enabled {
            return;
        }
        let Some(hit) = rule.forbidden.iter().find(|f| {
            module == f.source
                || module
                    .strip_prefix(f.source.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
        }) else {
            return;
        };
        let (line, column) = offset_to_line_col(self.source, offset);
        self.diagnostics.push(Diagnostic::new(
            self.file.clone(),
            line,
            column,
            "forbidden-imports",
            format!("Import from '{module}' is not allowed"),
            hit.message
                .clone()
                .unwrap_or_else(|| format!("Do not import '{}' directly.", hit.source)),
        ));
    }

    /// `style` attribute check for the `no-inline-style` rule.
    fn check_inline_style(&mut self, attr: &oxc_ast::ast::JSXAttribute<'_>) {
        let rule = &self.config.rules.inline_styles;
        if !rule.enabled {
            return;
        }
        let allowed = match &attr.value {
            Some(JSXAttributeValue::ExpressionContainer(ec)) => match &ec.expression {
                JSXExpression::ObjectExpression(obj) => {
                    !obj.properties.is_empty()
                        && obj.properties.iter().all(|p| match p {
                            ObjectPropertyKind::ObjectProperty(p) => {
                                p.key.static_name().is_some_and(|k| {
                                    k.as_str().is_some_and(|k| {
                                        rule.allow_properties.iter().any(|a| a == k)
                                    })
                                })
                            }
                            ObjectPropertyKind::MethodProperty(_)
                            | ObjectPropertyKind::SpreadProperty(_) => false,
                        })
                }
                _ => false,
            },
            _ => false,
        };
        if allowed {
            return;
        }
        let (line, column) = offset_to_line_col(self.source, attr.span.start as usize);
        self.diagnostics.push(Diagnostic::new(
            self.file.clone(),
            line,
            column,
            "no-inline-style",
            "Inline style attribute is not allowed".to_string(),
            "Use design system components or utility classes instead of `style`.".to_string(),
        ));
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
            self.diagnostics.push(Diagnostic::new(
                self.file.clone(),
                line,
                column,
                "one-off-values",
                format!("Arbitrary one-off value '{}' is not allowed", token),
                "Use a standard design system spacing/sizing scale token.".to_string(),
            ));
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

            if matched && let Some(current_scope) = self.scope_counts.last_mut() {
                let count = current_scope.entry(idx).or_insert(0);
                *count += 1;
                if *count > limit.max_per_component {
                    let (line, column) =
                        offset_to_line_col(self.source, opening.span.start as usize);
                    self.diagnostics.push(Diagnostic::new(
                        self.file.clone(),
                        line,
                        column,
                        "component-limits",
                        format!(
                            "Exceeded limit for <{} {}=\"{}\"> (found {}, max {})",
                            limit.component,
                            limit.prop_name,
                            limit.prop_value,
                            *count,
                            limit.max_per_component
                        ),
                        format!(
                            "Use at most {} <{} {}=\"{}\"> per component scope.",
                            limit.max_per_component,
                            limit.component,
                            limit.prop_name,
                            limit.prop_value
                        ),
                    ));
                }
            }
        }
    }
}

impl<'a> Visit<'a> for JsxLinter<'a> {
    fn visit_function(
        &mut self,
        it: &oxc_ast::ast::Function<'a>,
        flags: oxc_syntax::scope::ScopeFlags,
    ) {
        self.enter_fn();
        walk::walk_function(self, it, flags);
        self.leave_fn();
    }

    fn visit_arrow_function_expression(&mut self, it: &oxc_ast::ast::ArrowFunctionExpression<'a>) {
        self.enter_fn();
        walk::walk_arrow_function_expression(self, it);
        self.leave_fn();
    }

    fn visit_jsx_element(&mut self, it: &JSXElement<'a>) {
        walk::walk_jsx_element(self, it);
    }

    fn visit_jsx_opening_element(&mut self, it: &JSXOpeningElement<'a>) {
        if self.config.rules.raw_html.enabled
            && let JSXElementName::Identifier(ident) = &it.name
        {
            let tag = ident.name.as_str();
            if let Some(replacement) = self.config.rules.raw_html.replacements.get(tag) {
                let (line, column) = offset_to_line_col(self.source, it.span.start as usize);
                self.diagnostics.push(Diagnostic::new(
                    self.file.clone(),
                    line,
                    column,
                    "raw-html",
                    format!("Raw HTML element <{}> should not be used directly", tag),
                    format!("Use the design system component <{}> instead.", replacement),
                ));
            }
        }

        self.check_component_limits(it);
        walk::walk_jsx_opening_element(self, it);
    }

    fn visit_import_declaration(&mut self, it: &ImportDeclaration<'a>) {
        if let Some(module) = it.source.value.as_str() {
            self.check_forbidden_import(module, it.source.span.start as usize);
        }
        walk::walk_import_declaration(self, it);
    }

    fn visit_export_from_declaration(&mut self, it: &ExportFromDeclaration<'a>) {
        if let Some(module) = it.source.value.as_str() {
            self.check_forbidden_import(module, it.source.span.start as usize);
        }
        walk::walk_export_from_declaration(self, it);
    }

    fn visit_export_all_declaration(&mut self, it: &ExportAllDeclaration<'a>) {
        if let Some(module) = it.source.value.as_str() {
            self.check_forbidden_import(module, it.source.span.start as usize);
        }
        walk::walk_export_all_declaration(self, it);
    }

    fn visit_import_expression(&mut self, it: &ImportExpression<'a>) {
        if let Expression::StringLiteral(src) = &it.source
            && let Some(module) = src.value.as_str()
        {
            self.check_forbidden_import(module, src.span.start as usize);
        }
        walk::walk_import_expression(self, it);
    }

    fn visit_call_expression(&mut self, it: &CallExpression<'a>) {
        let callee = match &it.callee {
            Expression::Identifier(id) => Some(id.name.as_str()),
            _ => None,
        };
        if callee == Some("require")
            && let Some(Argument::StringLiteral(src)) = it.arguments.first()
            && let Some(module) = src.value.as_str()
        {
            self.check_forbidden_import(module, src.span.start as usize);
        }
        // Strings passed to `cn(...)`, `clsx(...)`, `cva(...)` are class lists.
        let is_class_fn = callee.is_some_and(|name| {
            self.config
                .rules
                .one_off_values
                .class_functions
                .iter()
                .any(|f| f == name)
        });
        let prev = self.in_class_attr;
        if is_class_fn {
            self.in_class_attr = true;
        }
        walk::walk_call_expression(self, it);
        self.in_class_attr = prev;
    }

    fn visit_jsx_attribute(&mut self, it: &oxc_ast::ast::JSXAttribute<'a>) {
        if matches!(&it.name, JSXAttributeName::Identifier(i) if i.name.as_str() == "style") {
            self.check_inline_style(it);
        }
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
    fn template_literal_expression_not_reported_twice() {
        let config = Config::default();
        let src = r#"export const A = () => <div className={`flex ${"p-[13px]"}`} />;"#;
        let diags = check_file(Path::new("A.tsx"), src, &config);
        assert_eq!(diags.len(), 1, "{diags:?}");
    }

    #[test]
    fn component_limit_counts_inside_callbacks() {
        let config = Config::default();
        let src = r#"
            export function List({ items }) {
                return (
                    <div>
                        <Button variant="primary">A</Button>
                        {items.map((i) => <Button variant="primary">{i}</Button>)}
                    </div>
                );
            }
        "#;
        let diags = check_file(Path::new("List.tsx"), src, &config);
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].rule, "component-limits");
    }

    #[test]
    fn component_limit_resets_between_components() {
        let config = Config::default();
        let src = r#"
            export const A = () => <Button variant="primary">A</Button>;
            export const B = () => <Button variant="primary">B</Button>;
        "#;
        assert!(check_file(Path::new("AB.tsx"), src, &config).is_empty());
    }

    #[test]
    fn css_comments_are_ignored() {
        let config = Config::default();
        let css = "/* old: #ff00aa */\n// rgb(1,2,3)\n.a { color: var(--c); }";
        let diags = check_file(Path::new("s.scss"), css, &config);
        assert!(diags.is_empty(), "{diags:?}");
    }

    #[test]
    fn scss_protocol_relative_url_preserves_following_declarations() {
        let config = Config::default();
        let scss = ".a { background: url(//cdn.example.com/a.png); color: #fff; } // #000";
        let diags = check_file(Path::new("s.scss"), scss, &config);
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].rule, "raw-colors");
        assert!(diags[0].message.contains("#fff"));
        assert_eq!(diags[0].column, 55);

        let svg_url = ".b { mask: url(icons.svg#fff); background: URL( //cdn.example.com/b.png ); color: rgb(1, 2, 3); }";
        let svg_diags = check_file(Path::new("b.scss"), svg_url, &config);
        assert_eq!(svg_diags.len(), 1, "{svg_diags:?}");
        assert!(svg_diags[0].message.contains("rgb(1, 2, 3)"));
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

    fn config_from(toml_src: &str) -> Config {
        toml::from_str(toml_src).unwrap()
    }

    #[test]
    fn class_helper_functions_are_checked() {
        let config = Config::default();
        let src = r#"
            const base = cva("rounded p-[13px]");
            export const A = () => <div className={cn("flex", cond && "mt-[7px]")} />;
            const other = foo("p-[1px]");
        "#;
        let diags = check_file(Path::new("A.tsx"), src, &config);
        let mut msgs: Vec<_> = diags.iter().map(|d| d.message.as_str()).collect();
        msgs.sort();
        assert_eq!(diags.len(), 2, "{msgs:?}");
        assert!(msgs[0].contains("mt-[7px]") && msgs[1].contains("p-[13px]"));
    }

    #[test]
    fn forbidden_imports_cover_all_import_forms() {
        let config = config_from(
            r#"
            [[rules.forbidden_imports.forbidden]]
            source = "@mui/material"
            message = "Use @acme/ui"
            "#,
        );
        let src = r#"
            import { Button } from "@mui/material";
            import Icon from "@mui/material/Icon";
            import ok from "@mui/materialx";
            export { X } from "@mui/material";
            export * from "@mui/material/styles";
            const a = require("@mui/material");
            const b = import("@mui/material");
        "#;
        let diags = check_file(Path::new("a.ts"), src, &config);
        assert_eq!(diags.len(), 6, "{diags:?}");
        assert!(diags.iter().all(|d| d.rule == "forbidden-imports"));
        assert_eq!(diags[0].help, "Use @acme/ui");
        assert_eq!(diags[0].line, 2);
    }

    #[test]
    fn inline_style_rule_is_opt_in_and_honors_allow_properties() {
        let src = r#"
            export const A = () => (
                <div>
                    <p style={{ color: "red" }} />
                    <p style={{ width: pct }} />
                    <p style={styles.x} />
                    <p style={{ ...rest }} />
                </div>
            );
        "#;
        assert!(
            check_file(Path::new("A.tsx"), src, &Config::default())
                .iter()
                .all(|d| d.rule != "no-inline-style")
        );

        let config = config_from(
            r#"
            [rules.inline_styles]
            enabled = true
            allow_properties = ["width"]
            "#,
        );
        let lines: Vec<_> = check_file(Path::new("A.tsx"), src, &config)
            .iter()
            .filter(|d| d.rule == "no-inline-style")
            .map(|d| d.line)
            .collect();
        assert_eq!(lines, vec![4, 6, 7]);
    }

    #[test]
    fn raw_color_allowlist_is_normalized() {
        let config = config_from(
            r##"
            [rules.raw_colors]
            allowlist = ["#FFF", "rgb(0,0,0)"]
            "##,
        );
        let css = ".a { color: #fff; background: rgb(0, 0, 0); border-color: #123456; }";
        let diags = check_file(Path::new("s.css"), css, &config);
        assert_eq!(diags.len(), 1);
        assert!(diags[0].message.contains("#123456"));
    }

    #[test]
    fn token_mapped_colors_are_fixable() {
        let config = config_from(
            r##"
            [rules.raw_colors.tokens]
            "#21201C" = "var(--color-ink)"
            "##,
        );
        let css = "a { color: #21201c; border: 1px solid #abcdef; }";
        let diags = check_file(Path::new("s.css"), css, &config);
        assert_eq!(diags.len(), 2);
        let (fixed, n) = crate::fix::apply(css, &diags);
        assert_eq!(n, 1);
        assert_eq!(
            fixed,
            "a { color: var(--color-ink); border: 1px solid #abcdef; }"
        );

        let tsx = r##"export const A = () => <div style={{ color: "#21201C" }} />;"##;
        let diags = check_file(Path::new("A.tsx"), tsx, &config);
        let (fixed, n) = crate::fix::apply(tsx, &diags);
        assert_eq!(n, 1);
        assert!(fixed.contains(r#"color: "var(--color-ink)""#), "{fixed}");
    }

    #[test]
    fn fix_is_skipped_when_string_has_escapes_before_color() {
        let config = config_from(
            r##"
            [rules.raw_colors.tokens]
            "#fff" = "var(--w)"
            "##,
        );
        // The `\u0041` escape shifts decoded offsets relative to the source.
        let src = r##"const s = "\u0041\u0042 #fff";"##;
        let diags = check_file(Path::new("a.ts"), src, &config);
        let (fixed, n) = crate::fix::apply(src, &diags);
        assert_eq!(n, 0);
        assert_eq!(fixed, src);
    }
}
