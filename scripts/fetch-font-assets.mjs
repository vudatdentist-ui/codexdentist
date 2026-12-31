import { createHash } from "node:crypto";
import { mkdir, readFile, rename, rm, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";

const assets = [
  {
    file: "archivo-400.ttf",
    url: "https://fonts.gstatic.com/s/archivo/v25/k3k6o8UDI-1M0wlSV9XAw6lQkqWY8Q82sJaRE-NWIDdgffTTNDNp8A.ttf",
    sha256: "01170409e32e22123a354fbaa7dcb5ca5300790bb77c05d569ec8fdc394e78c9",
  },
  {
    file: "archivo-500.ttf",
    url: "https://fonts.gstatic.com/s/archivo/v25/k3k6o8UDI-1M0wlSV9XAw6lQkqWY8Q82sJaRE-NWIDdgffTTBjNp8A.ttf",
    sha256: "bf52802dc93c0d9933f92a8d0da0126124f8c37a838b3cc513190036df14587d",
  },
  {
    file: "archivo-600.ttf",
    url: "https://fonts.gstatic.com/s/archivo/v25/k3k6o8UDI-1M0wlSV9XAw6lQkqWY8Q82sJaRE-NWIDdgffTT6jRp8A.ttf",
    sha256: "f3a513d89abf3bf1d5aa906b15f21eefe7a7c98a6cf6463929a0a4032639d264",
  },
  {
    file: "archivo-700.ttf",
    url: "https://fonts.gstatic.com/s/archivo/v25/k3k6o8UDI-1M0wlSV9XAw6lQkqWY8Q82sJaRE-NWIDdgffTT0zRp8A.ttf",
    sha256: "bed60488c2f5c0b24e01d931760b6f3e9a82619dcd081ed9bff643d9f4fd9e3d",
  },
  {
    file: "phudu-600.ttf",
    url: "https://fonts.gstatic.com/s/phudu/v6/0FlJVPSHk0ya-7OUeO_U-Lwm7PkKa2vUSw.ttf",
    sha256: "0ea48e02098a523193cb8ddcc06a3079c9bf825af68c6a4864d5a51b48678d14",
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
