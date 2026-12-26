#!/usr/bin/env node
// The three descriptions of the API must agree with each other and with what the app calls.
import { readFileSync, readdirSync } from "node:fs";
import { createRequire } from "node:module";

const { load } = createRequire(import.meta.url)("./source-loader.cjs");
const read = (file) => readFileSync(new URL(`../${file}`, import.meta.url), "utf8");
const problems = [];

const registered = new Set([...read("contracts/registry.yaml").matchAll(/^ +path: "?(\/api\/v1\/[^\s"]+)"?$/gm)].map((match) => match[1]));
const documented = new Set([...read("contracts/openapi.yaml").matchAll(/^ {2}"?(\/api\/v1\/[^\s"]+?)"?:$/gm)].map((match) => match[1]));
for (const route of registered) if (!documented.has(route)) problems.push(`openapi.yaml does not describe ${route}`);

const mounted = new Set([...read("rust-api/src/lib.rs").matchAll(/"(\/[^"\s]+)"/g)].map((match) => match[1]));
let called = 0;
for (const file of readdirSync(new URL("../src/spa/actions", import.meta.url))) {
  for (const [, route] of read(`src/spa/actions/${file}`).matchAll(/"(\/(?:actions|auth)\/[^"\s]+)"/g)) {
    called += 1;
    if (!mounted.has(route)) problems.push(`src/spa/actions/${file} calls ${route}, which the server does not have`);
  }
}

// Actions are enforced by the server alone; its own test compares it with this table.
const { canAccessView, viewRoutes } = load("src/lib/permissions.ts");
const [header, ...rows] = read("contracts/permissions.csv").trim().split(/\r?\n/).map((line) => line.split(","));
const views = rows.filter(([kind]) => kind === "view");
for (const [, view, ...cells] of views) {
  header.slice(2).forEach((role, index) => {
    if ((cells[index] === "1") !== canAccessView(role, view)) problems.push(`permissions.csv and the app disagree: ${view} for ${role}`);
  });
}
for (const view of Object.keys(viewRoutes)) if (!views.some(([, listed]) => listed === view)) problems.push(`permissions.csv lacks the view ${view}`);

if (registered.size === 0 || called === 0 || views.length === 0) problems.push("nothing was checked");
if (problems.length > 0) {
  console.error(`Contract verification failed:\n${problems.map((problem) => `  - ${problem}`).join("\n")}`);
  process.exit(1);
}
console.log(`Contracts verified: ${registered.size} routes, ${called} calls from the app, ${views.length} views.`);
