import { readFileSync } from "node:fs";
import path from "node:path";

const root = process.cwd();
const registryText = readFileSync(
  path.join(root, "contracts", "registry.yaml"),
  "utf8",
);
const libText = readFileSync(
  path.join(root, "rust-api", "src", "lib.rs"),
  "utf8",
);

const registryPaths = [
  ...new Set(
    [...registryText.matchAll(/path:\s*"?(\/api\/v1\/[^\s"]+)"?/g)].map(
      (match) => match[1],
    ),
  ),
].sort();

const mountedPaths = new Set(
  [...libText.matchAll(/"(\/[^"\s]+)"/g)].map(
    (match) => `/api/v1${match[1]}`,
  ),
);

const missing = registryPaths.filter((route) => !mountedPaths.has(route));

if (missing.length > 0) {
  console.error(
    `Rust API contract coverage check failed: ${missing.length}/${registryPaths.length} missing:`,
  );
  for (const route of missing) {
    console.error(`  - ${route}`);
  }
  process.exit(1);
}

console.log(
  `Rust API contract coverage verified: ${registryPaths.length}/${registryPaths.length} registry routes mounted (${mountedPaths.size} total endpoints).`,
);
