# design-lint

Fast Rust linter for design system rules in TSX/JSX and CSS/SCSS files.

## Features

- **Fast AST parsing**: Powered by `oxc_parser` & `oxc_ast` for `.tsx`/`.jsx`/`.ts`/`.js` files.
- **Parallel scanning**: Uses `ignore` (respects `.gitignore`) and `rayon` for multi-core file linting.
- **6 built-in design system rules**:
  1. `raw-colors` — Flags hardcoded hex (`#21201c`) and color functions (`rgb(...)`, `hsl(...)`) in JSX and CSS/SCSS.
  2. `one-off-values` — Flags arbitrary Tailwind/utility values like `p-[13px]` in `className` / `class`.
  3. `raw-html` — Flags raw HTML tags (`<button>`, `<input>`, `<a>`) when a design system component exists.
  4. `component-limits` — Enforces per-component limits (e.g., at most one `<Button variant="primary" />` per component scope).
  5. `forbidden-imports` — Forbids importing configured packages (`import`, `export … from`, `require()`, `import()`).
  6. `no-inline-style` — Flags `style={...}` attributes (opt-in; specific properties can be allowed).
- **Auto-fix**: `--fix` rewrites raw colors that you map to design tokens.
- **Inline suppression**: `design-lint-disable-next-line`, and friends, work in JS/TS and CSS comments.
- **Class helpers**: strings inside `cn()`, `clsx()`, `cva()`, `twMerge()`, `classnames()` are checked like `className`.

## Configuration (`design-lint.toml`)

See [`design-lint.toml`](design-lint.toml) for every option with its default. A missing file or section falls back to the defaults.

```toml
[rules.raw_colors]
allowlist = ["#ffffff"]                  # always accepted

[rules.raw_colors.tokens]                # used by --fix
"#21201c" = "var(--color-ink)"

[rules.inline_styles]
enabled = true
allow_properties = ["width", "height"]   # dynamic values are fine

[[rules.forbidden_imports.forbidden]]
source = "@mui/material"                 # also matches @mui/material/*
message = "Use @acme/ui instead."
```

### Auto-fix

`design-lint --fix` rewrites colors that have an entry in `[rules.raw_colors.tokens]` (hex or `rgb()/hsl()`, matched case- and whitespace-insensitively) and reports whatever is left. Fixes are skipped when the file text no longer matches what was linted.

### Suppressing diagnostics

```tsx
// design-lint-disable-next-line raw-colors, one-off-values -- legacy page
const a = <div className="p-[13px]" style={{ color: "#fff" }} />;
const b = <button />; /* design-lint-disable-line raw-html */

// design-lint-disable raw-html
...
// design-lint-enable raw-html
```

Without rule names a directive applies to all rules; text after `--` is a description. A `design-lint-disable` without `design-lint-enable` lasts until the end of the file.

## Install

```bash
# Prebuilt binary (Linux, macOS, Windows/Git Bash) with checksum verification
curl -fsSL https://raw.githubusercontent.com/ruslanlap/design-lint/main/scripts/install.sh | bash

# npm / npx (downloads the prebuilt binary; the command is still `design-lint`)
npx design-lint-cli .
npm install --save-dev design-lint-cli

# From source (needs Rust 1.98+)
cargo install design-lint
```

## Usage

```bash
design-lint [PATHS...] --config design-lint.toml --format text
```

Exit code is `0` when clean, `1` when issues are found, `2` on a config error. Add `--fix` to apply automatic fixes.

### Output formats (`--format`)

| Format   | Use it for |
|----------|------------|
| `text`   | Terminal (default) |
| `json`   | Custom tooling |
| `sarif`  | GitHub code scanning (`github/codeql-action/upload-sarif`) |
| `github` | Inline annotations on pull requests |

With `json`, `sarif` and `github`, stdout carries only the report; the summary goes to stderr.

## CI integration

### GitHub Action

```yaml
- uses: actions/checkout@v4
- uses: ruslanlap/design-lint@v0.1.0
  with:
    version: '0.1.0'
    paths: src
    config: design-lint.toml   # default
    format: github             # default; annotates the PR diff
```

Inputs: `paths`, `config`, `format`, `version` (default `latest`), `fail-on-issues` (default `true`).

### pre-commit

```yaml
repos:
  - repo: https://github.com/ruslanlap/design-lint
    rev: v0.1.0
    hooks:
      - id: design-lint
```

## Development

```bash
cargo test
```

Releases: push a tag `vX.Y.Z` that matches `Cargo.toml` and `npm/package.json`. The workflow builds binaries for 5 targets, creates the GitHub release, and publishes to crates.io / npm when `CARGO_REGISTRY_TOKEN` / `NPM_TOKEN` secrets are set.
