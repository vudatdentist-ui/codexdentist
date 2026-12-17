#!/usr/bin/env node
import { existsSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { buildContracts } from "./generate-contracts.mjs";

const rootDir = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const { summary, files } = buildContracts(rootDir);

const mismatches = [];
for (const [relPath, expected] of Object.entries(files)) {
  const fullPath = join(rootDir, relPath);
  if (!existsSync(fullPath)) {
    mismatches.push(`${relPath}: missing file`);
    continue;
  }
  const actual = readFileSync(fullPath, "utf8").replace(/\r\n/g, "\n");
  if (actual !== expected) {
    mismatches.push(`${relPath}: out of date with src/ (run "npm run contracts:generate")`);
  }
}

if (mismatches.length > 0) {
  console.error("Contract verification failed:");
  for (const issue of mismatches) {
    console.error(`  - ${issue}`);
  }
  process.exit(1);
}

console.log(
  `Contracts verified: ${summary.workspaces} workspaces, ${summary.actions} actions, ${summary.apiRoutes} api routes, ${summary.binaryRoutes} binary routes, ${summary.permissionViews} view permissions, ${summary.permissionActions} action permissions.`,
);
