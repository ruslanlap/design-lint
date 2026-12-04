# design-lint

Fast Rust linter for design system rules in TSX/JSX and CSS/SCSS files.

## Features

- **Fast AST parsing**: Powered by `oxc_parser` & `oxc_ast` for `.tsx`/`.jsx`/`.ts`/`.js` files.
- **Parallel scanning**: Uses `ignore` (respects `.gitignore`) and `rayon` for multi-core file linting.
- **4 built-in design system rules**:
  1. `raw-colors` — Flags hardcoded hex (`#21201c`) and color functions (`rgb(...)`, `hsl(...)`) in JSX and CSS/SCSS.
  2. `one-off-values` — Flags arbitrary Tailwind/utility values like `p-[13px]` in `className` / `class`.
  3. `raw-html` — Flags raw HTML tags (`<button>`, `<input>`, `<a>`) when a design system component exists.
  4. `component-limits` — Enforces per-component limits (e.g., at most one `<Button variant="primary" />` per component scope).

## Configuration (`design-lint.toml`)

```toml
[rules.raw_html]
enabled = true
replacements = { button = "Button", input = "Input", a = "Link" }

[rules.one_off_values]
enabled = true
allow_arbitrary = false
allowlist = []

[rules.raw_colors]
enabled = true
allow_hex = false

[rules.component_limits]
enabled = true

[[rules.component_limits.limits]]
component = "Button"
prop_name = "variant"
prop_value = "primary"
max_per_component = 1
```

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

Exit code is `0` when clean, `1` when issues are found, `2` on a config error.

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
- uses: ruslanlap/design-lint@v1
  with:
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
