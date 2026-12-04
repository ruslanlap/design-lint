#!/usr/bin/env bash
# Downloads a design-lint release binary and verifies its checksum.
#
#   curl -fsSL https://raw.githubusercontent.com/ruslanlap/design-lint/main/scripts/install.sh | bash
#
# Environment:
#   DESIGN_LINT_VERSION   release tag without the leading "v" (default: latest)
#   DESIGN_LINT_BIN_DIR   install directory (default: $HOME/.local/bin)
#   DESIGN_LINT_BASE_URL  override the download base URL (testing / mirrors)
set -euo pipefail

REPO="ruslanlap/design-lint"
VERSION="${DESIGN_LINT_VERSION:-latest}"
BIN_DIR="${DESIGN_LINT_BIN_DIR:-$HOME/.local/bin}"

os="$(uname -s)"
arch="$(uname -m)"
case "$os-$arch" in
  Linux-x86_64)            asset="design-lint-x86_64-unknown-linux-musl" ;;
  Linux-aarch64|Linux-arm64) asset="design-lint-aarch64-unknown-linux-musl" ;;
  Darwin-x86_64)           asset="design-lint-x86_64-apple-darwin" ;;
  Darwin-arm64)            asset="design-lint-aarch64-apple-darwin" ;;
  MINGW*-x86_64|MSYS*-x86_64|CYGWIN*-x86_64) asset="design-lint-x86_64-pc-windows-msvc.exe" ;;
  *) echo "design-lint: unsupported platform $os-$arch" >&2; exit 1 ;;
esac

if [ -n "${DESIGN_LINT_BASE_URL:-}" ]; then
  base="$DESIGN_LINT_BASE_URL"
elif [ "$VERSION" = "latest" ]; then
  base="https://github.com/$REPO/releases/latest/download"
else
  base="https://github.com/$REPO/releases/download/v${VERSION#v}"
fi

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
  else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

curl -fsSL "$base/$asset" -o "$tmp/$asset"
curl -fsSL "$base/$asset.sha256" -o "$tmp/$asset.sha256"

expected="$(cut -d' ' -f1 "$tmp/$asset.sha256")"
actual="$(sha256 "$tmp/$asset")"
if [ "$expected" != "$actual" ]; then
  echo "design-lint: checksum mismatch for $asset (expected $expected, got $actual)" >&2
  exit 1
fi

name="design-lint"
case "$asset" in *.exe) name="design-lint.exe" ;; esac
mkdir -p "$BIN_DIR"
install -m 0755 "$tmp/$asset" "$BIN_DIR/$name"
echo "design-lint installed to $BIN_DIR/$name"
