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

## Usage

```bash
cargo run -- [PATHS...] --config design-lint.toml
```

## Development

```bash
cargo test
```
