"use strict";

const path = require("path");

// Maps Node's platform/arch to the release asset name.
function assetName(platform = process.platform, arch = process.arch) {
  const key = `${platform}-${arch}`;
  const table = {
    "linux-x64": "design-lint-x86_64-unknown-linux-musl",
    "linux-arm64": "design-lint-aarch64-unknown-linux-musl",
    "darwin-x64": "design-lint-x86_64-apple-darwin",
    "darwin-arm64": "design-lint-aarch64-apple-darwin",
    "win32-x64": "design-lint-x86_64-pc-windows-msvc.exe",
  };
  const name = table[key];
  if (!name) throw new Error(`design-lint: unsupported platform ${key}`);
  return name;
}

function binaryPath(platform = process.platform) {
  const file = platform === "win32" ? "design-lint.exe" : "design-lint";
  return path.join(__dirname, "..", "vendor", file);
}

module.exports = { assetName, binaryPath };
