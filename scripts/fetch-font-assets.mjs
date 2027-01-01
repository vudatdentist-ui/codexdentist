import { createHash } from "node:crypto";
import { mkdir, readFile, rename, rm, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";

const assets = [
  {
    file: "manrope-400.ttf",
    url: "https://fonts.gstatic.com/s/manrope/v23/xn7_YHE41ni1AdIRqAuZuw1Bx9mbZk79FO_F.ttf",
    sha256: "ed335894f8d954263675f7e457bf657374d8b7be629be4dc43aef97c309ad3ae",
  },
  {
    file: "manrope-500.ttf",
    url: "https://fonts.gstatic.com/s/manrope/v23/xn7_YHE41ni1AdIRqAuZuw1Bx9mbZk7PFO_F.ttf",
    sha256: "437dc9f921739a6893128fa4dfc299424951148475815a9a213a46457878c42b",
  },
  {
    file: "manrope-600.ttf",
    url: "https://fonts.gstatic.com/s/manrope/v23/xn7_YHE41ni1AdIRqAuZuw1Bx9mbZk4jE-_F.ttf",
    sha256: "68ed4be49ec7d32f07b42f9232dc01ca1df7a77be1d9b0731aac74db58235f34",
  },
  {
    file: "manrope-700.ttf",
    url: "https://fonts.gstatic.com/s/manrope/v23/xn7_YHE41ni1AdIRqAuZuw1Bx9mbZk4aE-_F.ttf",
    sha256: "ea1f264039fed13fd36e6d6f49fcae4fe7007def02cf2972b5c7f6d6f1349d06",
  },
  {
    file: "manrope-800.ttf",
    url: "https://fonts.gstatic.com/s/manrope/v23/xn7_YHE41ni1AdIRqAuZuw1Bx9mbZk59E-_F.ttf",
    sha256: "a8291b05b2732801abdbbb6d06866c57431c3b990638462423e692151b5e0895",
  },
];

const directory = fileURLToPath(new URL("../public/fonts/", import.meta.url));
await mkdir(directory, { recursive: true });

function digest(bytes) {
  return createHash("sha256").update(bytes).digest("hex");
}

async function verified(path, expected) {
  try {
    return digest(await readFile(path)) === expected;
  } catch (error) {
    if (error && typeof error === "object" && "code" in error && error.code === "ENOENT") return false;
    throw error;
  }
}

for (const asset of assets) {
  const target = `${directory}/${asset.file}`;
  if (await verified(target, asset.sha256)) continue;

  const response = await fetch(asset.url, {
    headers: { "User-Agent": "CodexDentist-font-assets/1.0" },
    redirect: "follow",
  });
  if (!response.ok) throw new Error(`${asset.file}: HTTP ${response.status}`);

  const bytes = Buffer.from(await response.arrayBuffer());
  const actual = digest(bytes);
  if (actual !== asset.sha256) {
    throw new Error(`${asset.file}: checksum mismatch (expected ${asset.sha256}, got ${actual})`);
  }

  const temporary = `${target}.tmp-${process.pid}`;
  try {
    await writeFile(temporary, bytes, { flag: "wx" });
    await rename(temporary, target);
  } finally {
    await rm(temporary, { force: true });
  }
}

console.log("Verified complete self-hosted Vietnamese font assets.");
