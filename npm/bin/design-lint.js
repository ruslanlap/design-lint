#!/usr/bin/env node
"use strict";

const { spawnSync } = require("child_process");
const fs = require("fs");
const { binaryPath } = require("../lib/platform");

// DESIGN_LINT_BINARY lets users point at their own build.
const bin = process.env.DESIGN_LINT_BINARY || binaryPath();

if (!fs.existsSync(bin)) {
  console.error(`design-lint: binary not found at ${bin}. Reinstall the package (the postinstall download may have been skipped).`);
  process.exit(2);
}

const result = spawnSync(bin, process.argv.slice(2), { stdio: "inherit" });
if (result.error) {
  console.error(`design-lint: ${result.error.message}`);
  process.exit(2);
}
process.exit(result.status === null ? 2 : result.status);
