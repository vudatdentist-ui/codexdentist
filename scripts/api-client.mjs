// The one way test scripts talk to a running server: JSON over the public HTTP API.
import { readFileSync } from "node:fs";

export const baseUrl = (process.env.TEST_BASE_URL ?? "http://127.0.0.1:3000").replace(/\/$/, "");
export const smokePassword = process.env.SMOKE_USER_PASSWORD ?? "CodexSmoke2026!";

const loopback = new Set(["localhost", "127.0.0.1", "[::1]"]);

/** Tests write synthetic records, so they only run against a disposable local installation. */
export function requireDisposableInstallation() {
  const database = new URL(process.env.DATABASE_URL ?? "invalid:");
  const redirected = [...database.searchParams.keys()].some((key) => /^(host|hostaddr|database|dbname|port|service)$/i.test(key));
  if (process.env.NODE_ENV !== "test" || !loopback.has(new URL(baseUrl).hostname) || !loopback.has(database.hostname) || redirected) {
    throw new Error("This test needs NODE_ENV=test and an explicit disposable loopback server and database.");
  }
}

export async function call(path, { method = "GET", cookie, body, headers } = {}) {
  const response = await fetch(`${baseUrl}${path}`, {
    method,
    redirect: "manual",
    signal: AbortSignal.timeout(60_000),
    headers: {
      ...(cookie ? { cookie } : {}),
      ...(method === "GET" ? {} : { origin: baseUrl }),
      ...(body === undefined || body instanceof FormData ? {} : { "content-type": "application/json" }),
      ...headers,
    },
    body: body === undefined || body instanceof FormData ? body : JSON.stringify(body),
  });
  const text = await response.text();
  let json = null;
  try { json = JSON.parse(text); } catch { /* not every route answers JSON */ }
  return { status: response.status, headers: response.headers, text, json };
}

export const workspace = (cookie, view) => call(`/api/v1/workspaces/${view}`, { cookie });
export const action = (cookie, name, body = {}, options = {}) =>
  call(`/api/v1/actions/${name}`, { ...options, method: "POST", cookie, body });

/** Actions that have really changed something in this run. */
export const succeeded = new Set();

/** Every action the server mounts, read from its router. */
export const mountedActions = () => [...new Set([...readFileSync(new URL("../rust-api/src/lib.rs", import.meta.url), "utf8")
  .matchAll(/"\/actions\/([\w/-]+)"/g)].map((match) => match[1]))];

/** Run an action that must succeed and return its JSON answer. */
export async function act(cookie, name, body) {
  const result = await action(cookie, name, body);
  if (result.status < 200 || result.status > 299) throw new Error(`${name} returned HTTP ${result.status}: ${result.text.slice(0, 300)}`);
  succeeded.add(name);
  return result.json;
}

export async function tryLogin(email, password = smokePassword, options = {}) {
  const result = await call("/api/v1/auth/login", { method: "POST", body: { email, password }, ...options });
  const setCookie = result.headers.get("set-cookie") ?? "";
  return { ...result, setCookie, cookie: result.status === 200 ? setCookie.split(";", 1)[0] : "" };
}

export async function login(email, password = smokePassword) {
  const result = await tryLogin(email, password);
  if (!result.cookie) throw new Error(`Login failed for ${email}: HTTP ${result.status}`);
  return result.cookie;
}

export async function assertHealthy() {
  const [health, readiness] = await Promise.all([call("/api/v1/health"), call("/api/v1/readiness")]);
  if (health.json?.status !== "ok" || readiness.status !== 200) {
    throw new Error(`Server is not ready: health ${health.status}, readiness ${readiness.status}`);
  }
}
