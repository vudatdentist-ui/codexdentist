import { execFileSync } from "node:child_process";
import { performance } from "node:perf_hooks";

const RUST_API_URL = (process.env.RUST_API_URL || "http://127.0.0.1:8080").replace(/\/$/, "");
const NEXT_APP_URL = (process.env.NEXT_APP_URL || "http://127.0.0.1:3000").replace(/\/$/, "");
const RUST_PID = process.env.RUST_PID || "";
const NEXT_PID = process.env.NEXT_PID || "";

function readRssMib(pid) {
  if (!pid) return null;
  try {
    const kb = Number(execFileSync("ps", ["-o", "rss=", "-p", String(pid)], { encoding: "utf8" }).trim());
    return Number.isFinite(kb) ? Number((kb / 1024).toFixed(1)) : null;
  } catch {
    return null;
  }
}

function percentile(sorted, p) {
  if (sorted.length === 0) return 0;
  const idx = Math.min(sorted.length - 1, Math.ceil((p / 100) * sorted.length) - 1);
  return Number(sorted[idx].toFixed(1));
}

async function bench(name, baseUrl, paths, cookie, totalRequests = 120, concurrency = 12) {
  const latencies = [];
  let cursor = 0;
  let errors = 0;

  async function worker() {
    while (true) {
      const i = cursor++;
      if (i >= totalRequests) break;
      const target = `${baseUrl}${paths[i % paths.length]}`;
      const start = performance.now();
      const res = await fetch(target, { headers: { cookie }, redirect: "manual" });
      await res.arrayBuffer();
      const ms = performance.now() - start;
      if (res.status >= 400) errors++;
      latencies.push(ms);
    }
  }

  await Promise.all(Array.from({ length: concurrency }, () => worker()));
  latencies.sort((a, b) => a - b);
  return {
    name,
    requests: totalRequests,
    errors,
    p50Ms: percentile(latencies, 50),
    p95Ms: percentile(latencies, 95),
    maxMs: percentile(latencies, 100),
  };
}

const loginRes = await fetch(`${RUST_API_URL}/api/v1/auth/login`, {
  method: "POST",
  headers: { "content-type": "application/json", origin: NEXT_APP_URL },
  body: JSON.stringify({ email: "owner@nhavista.vn", password: "demo1234" }),
});
if (!loginRes.ok) throw new Error(`Benchmark login failed: ${loginRes.status}`);
const cookie = loginRes.headers.get("set-cookie").split(";", 1)[0];

const rustPaths = [
  "/api/v1/workspaces/dashboard",
  "/api/v1/workspaces/patients?includeAmountDue=true",
  "/api/v1/workspaces/schedule?scope=today",
  "/api/v1/workspaces/billing",
  "/api/v1/workspaces/reports",
  "/api/v1/workspaces/settings",
];
const nextPaths = ["/dashboard", "/patients", "/schedule", "/billing", "/reports", "/settings"];

const rssBeforeRust = readRssMib(RUST_PID);
const rssBeforeNext = readRssMib(NEXT_PID);

const rustStats = await bench("Rust API (JSON)", RUST_API_URL, rustPaths, cookie);
const nextStats = await bench("Next.js SSR (with Rust API)", NEXT_APP_URL, nextPaths, cookie);

const rssAfterRust = readRssMib(RUST_PID);
const rssAfterNext = readRssMib(NEXT_PID);

await fetch(`${RUST_API_URL}/api/v1/auth/logout`, {
  method: "POST",
  headers: { cookie, origin: NEXT_APP_URL },
});

const summary = {
  rust: { ...rustStats, rssBeforeMib: rssBeforeRust, rssAfterMib: rssAfterRust },
  next: { ...nextStats, rssBeforeMib: rssBeforeNext, rssAfterMib: rssAfterNext },
  ramReductionPct:
    rssAfterRust && rssAfterNext
      ? Number((((rssAfterNext - rssAfterRust) / rssAfterNext) * 100).toFixed(1))
      : null,
};

console.log("=== G5 PERFORMANCE & RAM BENCHMARK ===");
console.log(JSON.stringify(summary, null, 2));

if (rustStats.errors > 0 || nextStats.errors > 0) {
  throw new Error(`Benchmark encountered HTTP errors: rust=${rustStats.errors}, next=${nextStats.errors}`);
}
if (rustStats.p95Ms > 1000) {
  throw new Error(`Rust API p95 latency regression: ${rustStats.p95Ms}ms > 1000ms`);
}
