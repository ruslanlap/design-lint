# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

`design-lint` is a single-binary Rust CLI that lints TSX/JSX/TS/JS and CSS/SCSS files for design-system violations. Rules: `raw-colors`, `one-off-values`, `raw-html`, `component-limits`, `forbidden-imports`, `no-inline-style` (see README.md for what each does).

## Commands

```bash
cargo build
cargo test                                   # all tests (unit tests live in src/checker.rs)
cargo test detects_raw_html_elements         # single test by name
cargo run -- path/to/src --config design-lint.toml
cargo fmt && cargo clippy --all-targets -- -D warnings   # CI runs fmt --check, clippy, and test --locked
```

Toolchain: edition 2024, and the `oxc_*` 0.161 crates require **rustc ≥ 1.98** (declared as `rust-version`); an older toolchain fails at dependency resolution — run `rustup update stable`. `Cargo.lock` is committed; CI uses `--locked`.

CLI exit codes: `0` no issues, `1` issues found, `2` config read/parse error. `--format text|json|sarif|github` selects the output (rendered by `report::render`); text is `file:line:col [rule] message` plus a `help:` line, sorted by file/line/col. For non-text formats stdout holds only the report and the summary goes to stderr.

## Architecture

Modules wired together by `src/main.rs`:

- **`main.rs`** — clap CLI → load config → collect files with `ignore::WalkBuilder` (respects `.gitignore`) filtered by extension → lint in parallel with `rayon` → sort and print. If the `--config` path (default `design-lint.toml`) does not exist, it silently falls back to `Config::default()`. Unreadable files are silently skipped.
- **`config.rs`** — serde/TOML structs, every level `#[serde(default)]`, so any section or field may be omitted. `Config::default()` mirrors the repo's `design-lint.toml`; keep them in sync. Tests use `Config::default()`.
- **`checker.rs`** — `check_file` dispatches by extension:
  - **CSS/SCSS**: regex-only scan for `raw-colors` (no parsing) over text where comments are first blanked out by `mask_css_comments` (`/* */`, plus `//` for `.scss` only), preserving byte offsets. No other rule applies to stylesheets.
  - **JS/TS**: parse with `oxc_parser`, then walk the AST with the `JsxLinter` visitor (`oxc_ast_visit::Visit`). Parse errors are ignored; whatever AST oxc recovers is linted.
- **`suppress.rs`** — inline `design-lint-disable[-next-line|-line]` / `design-lint-enable` directives, scanned from raw source text (any comment syntax) and applied by `check_file` as the last step, so they work for CSS and JS alike and also drop the fixes of suppressed diagnostics.
- **`fix.rs`** — applies `Diagnostic.fix` replacements (`--fix`). Fixes carry the expected `original` text and are skipped if the file differs, because JS string-literal offsets are computed on the *decoded* value and are wrong after escape sequences.
- **`report.rs`** — `Diagnostic` struct (`rule` is a `&'static str` kebab-case ID), the `Format` enum and one renderer per format. New rules must also be added to the `RULES` table there (SARIF rule metadata).

### How the JSX visitor works

- Raw colors go through `raw_color_diagnostics` (shared by CSS and JS): applies `raw_colors.allowlist` and attaches a `Fix` when the color is in `raw_colors.tokens`.
- `raw-colors` runs on **every** string literal and template-literal quasi in the file, not only in JSX.
- `one-off-values` only runs while the `in_class_attr` flag is set: inside a `className`/`class` attribute (`visit_jsx_attribute`) or inside a call to one of `one_off_values.class_functions` (`visit_call_expression`).
- `forbidden-imports` hooks `visit_import_declaration`, `visit_export_from_declaration` (re-exports are a separate node from `ExportNamedDeclaration` in oxc 0.161), `visit_export_all_declaration`, `visit_import_expression`, and `require("…")` calls. `no-inline-style` hooks `visit_jsx_attribute` and is off by default.
- `raw-html` checks lowercase `JSXElementName::Identifier` tags against `raw_html.replacements`.
- `component-limits` keeps a stack `scope_counts` of per-limit counters; a new scope is pushed only by the **outermost** function/arrow (`fn_depth == 0`), so nested callbacks (e.g. `items.map(() => <Button variant="primary"/>)`) count towards the enclosing component. A component defined inside another function therefore shares its parent's scope. Only string-valued props (`"x"` or `{"x"}`) match.
- Line/column come from `offset_to_line_col(source, byte_offset)`; for string literals the offset is `span.start + 1` to skip the opening quote. Keep that convention when adding text-based checks.
- `visit_template_literal` only checks the quasis; `${"..."}` string expressions are covered by `visit_string_literal` via `walk_template_literal` — don't check them again (that caused duplicate diagnostics).

### Adding a rule

1. Add a `XxxConfig` struct with a `Default` impl in `config.rs` and a field on `RulesConfig`.
2. Implement the check in `checker.rs` (a `JsxLinter` method / visitor hook for JS, or in `check_css_file`), gated on `enabled`.
3. If the rule can be fixed mechanically, set `Diagnostic::with_fix`.
4. Add a unit test in `checker.rs`'s `tests` module and document the rule + config section in README.md and `design-lint.toml`.

Regexes are compiled once via `OnceLock` helper functions (`hex_color_re`, etc.); follow that pattern since files are linted in parallel.

## Distribution (outside `src/`)

Release assets are raw binaries named `design-lint-<target>[.exe]` plus a `.sha256` file each (no archives). Three consumers depend on that naming and must change together: `.github/workflows/release.yml` (matrix `asset`), `scripts/install.sh` (also used by `action.yml`), and `npm/lib/platform.js`. The npm package is published as `design-lint-cli` (the name `design-lint` is taken on npm) and downloads the binary for its own version in `postinstall`. `DESIGN_LINT_BASE_URL` overrides the download location in both installers, which is how to test them locally against a `python3 -m http.server`. Tags `vX.Y.Z` must match `Cargo.toml` and `npm/package.json` (checked in the release workflow).

## Gotchas

- `cargo build` once reported "Fresh" with stale sources in this environment (binary lacked new flags); `cargo clean -p design-lint` fixes it. If a CLI change seems to have no effect, rebuild before debugging.
- oxc 0.161 API differs from older docs/blog posts: `ObjectPropertyKind::SpreadProperty`, `ExportFromDeclaration`, `PropertyKey::static_name()` returns a `StaticPropertyName` (use `.as_str()`). Read `~/.cargo/registry/src/*/oxc_ast-0.161.0/src/ast/js.rs` rather than guessing.
