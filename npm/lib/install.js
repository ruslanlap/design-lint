"use strict";

// Downloads the prebuilt binary matching this package's version from the
// GitHub release and verifies its SHA-256 checksum.
//
// Environment:
//   DESIGN_LINT_BASE_URL   override the download base URL (testing / mirrors)
//   DESIGN_LINT_SKIP_DOWNLOAD=1  skip the download (e.g. when using DESIGN_LINT_BINARY)

const crypto = require("crypto");
const fs = require("fs");
const path = require("path");
const { assetName, binaryPath } = require("./platform");
const { version } = require("../package.json");

async function download(url) {
  const res = await fetch(url, { redirect: "follow" });
  if (!res.ok) throw new Error(`GET ${url} failed: ${res.status} ${res.statusText}`);
  return Buffer.from(await res.arrayBuffer());
}

async function main() {
  if (process.env.DESIGN_LINT_SKIP_DOWNLOAD === "1") return;

  const asset = assetName();
  const base =
    process.env.DESIGN_LINT_BASE_URL ||
    `https://github.com/ruslanlap/design-lint/releases/download/v${version}`;

  const [binary, sumFile] = await Promise.all([
    download(`${base}/${asset}`),
    download(`${base}/${asset}.sha256`),
  ]);

  const expected = sumFile.toString("utf8").trim().split(/\s+/)[0];
  const actual = crypto.createHash("sha256").update(binary).digest("hex");
  if (expected !== actual) {
    throw new Error(`checksum mismatch for ${asset}: expected ${expected}, got ${actual}`);
  }

  const dest = binaryPath();
  fs.mkdirSync(path.dirname(dest), { recursive: true });
  fs.writeFileSync(dest, binary, { mode: 0o755 });
}

main().catch((err) => {
  console.error(`design-lint: failed to install binary: ${err.message}`);
  console.error("Build from source instead: cargo install design-lint");
  process.exit(1);
});
