import test from "node:test";
import assert from "node:assert/strict";
import http from "node:http";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { load } = require("./audit-source-loader.cjs");

function loadRustApi(env = {}, headerMap = {}, cookieMap = {}) {
  let headersCalls = 0;
  let cookiesCalls = 0;
  const nextHeadersMock = {
    async headers() {
      headersCalls++;
      const normalized = new Map(
        Object.entries(headerMap).map(([k, v]) => [k.toLowerCase(), v]),
      );
      return {
        get(name) {
          return normalized.get(String(name).toLowerCase()) ?? null;
        },
      };
    },
    async cookies() {
      cookiesCalls++;
      return {
        get(name) {
          return Object.hasOwn(cookieMap, name) ? { name, value: cookieMap[name] } : undefined;
        },
      };
    },
  };

  const cache = new Map();
  const globals = {
    process: { env: { ...env } },
  };
  const mocks = {
    "next/headers": nextHeadersMock,
  };

  const config = load("src/lib/rust-api/config.ts", mocks, globals, cache);
  const client = load("src/lib/rust-api/client.ts", mocks, globals, cache);
  const workspaces = load("src/lib/rust-api/workspaces.ts", mocks, globals, cache);

  return {
    config,
    client,
    workspaces,
    getHeaderReads: () => headersCalls,
    getCookieReads: () => cookiesCalls,
  };
}

function startLoopbackServer(handler) {
  return new Promise((resolve) => {
    const server = http.createServer(handler);
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      resolve({
        baseUrl: `http://127.0.0.1:${address.port}`,
        close: () => new Promise((done) => server.close(done)),
      });
    });
  });
}

test("module flag parsing supports empty, comma-separated lists, wave aliases, and all", () => {
  const { config } = loadRustApi();

  assert.equal(config.isRustModuleEnabled("dashboard", ""), false);
  assert.equal(config.isRustModuleEnabled("reports", "   "), false);

  assert.equal(config.isRustModuleEnabled("dashboard", "dashboard,reports"), true);
  assert.equal(config.isRustModuleEnabled("reports", " dashboard , REPORTS "), true);
  assert.equal(config.isRustModuleEnabled("billing", "dashboard,reports"), false);

  assert.equal(config.isRustModuleEnabled("dashboard", "wave-a"), true);
  assert.equal(config.isRustModuleEnabled("patients", "wave-a"), true);
  assert.equal(config.isRustModuleEnabled("task-inbox", "wave-a"), true);
  assert.equal(config.isRustModuleEnabled("staff-directory", "wave-a"), true);
  assert.equal(config.isRustModuleEnabled("billing", "wave-a"), false);

  assert.equal(config.isRustModuleEnabled("billing", "all"), true);
  assert.equal(config.isRustModuleEnabled("settings", "ALL"), true);
  assert.equal(config.isRustModuleEnabled("employee-app", "*"), true);
  assert.equal(config.isRustModuleEnabled("", "all"), false);
});

test("URL validation accepts loopback HTTP and HTTPS, and rejects insecure or malformed URLs", () => {
  const { config } = loadRustApi();

  assert.equal(config.rustApiBaseUrl("http://127.0.0.1:8080"), "http://127.0.0.1:8080");
  assert.equal(config.rustApiBaseUrl("http://localhost:8080/"), "http://localhost:8080");
  assert.equal(config.rustApiBaseUrl("http://[::1]:8080/"), "http://[::1]:8080");
  assert.equal(
    config.rustApiBaseUrl("https://api.codexdentist.internal/rust/"),
    "https://api.codexdentist.internal/rust",
  );

  // Rejects non-loopback plaintext HTTP, credentials, query/hash, non-HTTP schemes, and invalid URLs
  assert.equal(config.rustApiBaseUrl(""), null);
  assert.equal(config.rustApiBaseUrl("http://api.codexdentist.com"), null);
  assert.equal(config.rustApiBaseUrl("https://user:pass@api.codexdentist.internal"), null);
  assert.equal(config.rustApiBaseUrl("https://api.codexdentist.internal?foo=1"), null);
  assert.equal(config.rustApiBaseUrl("https://api.codexdentist.internal#frag"), null);
  assert.equal(config.rustApiBaseUrl("ftp://127.0.0.1:8080"), null);
  assert.equal(config.rustApiBaseUrl("not-a-url"), null);
});

test("loadWorkspaceWithRustFlag falls back with zero header/network overhead when disabled", async () => {
  const runtime = loadRustApi({
    CODEX_RUST_API_URL: "http://127.0.0.1:1",
    CODEX_RUST_API_MODULES: "reports",
  });

  let fallbackCalls = 0;
  const result = await runtime.workspaces.loadWorkspaceWithRustFlag(
    "dashboard",
    "/workspaces/dashboard",
    {},
    async () => {
      fallbackCalls++;
      return { source: "next-prisma" };
    },
  );

  assert.deepEqual(result, { source: "next-prisma" });
  assert.equal(fallbackCalls, 1);
  assert.equal(runtime.getHeaderReads(), 0);
  assert.equal(runtime.getCookieReads(), 0);
});

test("live loopback HTTP mock verifies forwarded Cookie, Host, query serialization, and Origin", async () => {
  const received = [];
  const server = await startLoopbackServer((req, res) => {
    const chunks = [];
    req.on("data", (chunk) => chunks.push(chunk));
    req.on("end", () => {
      const bodyText = Buffer.concat(chunks).toString("utf8");
      received.push({
        method: req.method,
        url: req.url,
        headers: req.headers,
        body: bodyText ? JSON.parse(bodyText) : null,
      });
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ ok: true, from: "rust-api", url: req.url }));
    });
  });

  try {
    const runtime = loadRustApi(
      {
        CODEX_RUST_API_URL: server.baseUrl,
        CODEX_RUST_API_MODULES: "wave-a",
      },
      {
        host: "nhavista.codexdentist.com",
        origin: "https://nhavista.codexdentist.com",
      },
      {
        codexdentist_session: "signed-payload.signature123",
      },
    );

    let fallbackCalled = false;
    const workspaceData = await runtime.workspaces.loadWorkspaceWithRustFlag(
      "reports",
      "/workspaces/reports",
      {
        clinicId: "clinic-q1",
        from: "2026-01-01",
        to: "2026-01-31",
        includeAmountDue: true,
        ignoredNull: null,
        ignoredUndefined: undefined,
      },
      async () => {
        fallbackCalled = true;
        return { ok: false };
      },
    );

    assert.equal(fallbackCalled, false);
    assert.equal(workspaceData.ok, true);
    assert.equal(workspaceData.from, "rust-api");

    const actionData = await runtime.client.callRustAction("/actions/patients/createPatientAction", {
      clinicId: "clinic-q1",
      code: "P-001",
    });
    assert.equal(actionData.ok, true);

    assert.equal(received.length, 2);

    const [wsReq, actionReq] = received;
    assert.equal(wsReq.method, "GET");
    assert.equal(
      wsReq.url,
      "/api/v1/workspaces/reports?clinicId=clinic-q1&from=2026-01-01&to=2026-01-31&includeAmountDue=true",
    );
    assert.equal(wsReq.headers.cookie, "codexdentist_session=signed-payload.signature123");
    assert.equal(wsReq.headers.host, "nhavista.codexdentist.com");
    assert.equal(wsReq.headers["x-forwarded-host"], "nhavista.codexdentist.com");
    assert.equal(wsReq.headers["cache-control"], "no-store");

    assert.equal(actionReq.method, "POST");
    assert.equal(actionReq.url, "/api/v1/actions/patients/createPatientAction");
    assert.equal(actionReq.headers.cookie, "codexdentist_session=signed-payload.signature123");
    assert.equal(actionReq.headers.host, "nhavista.codexdentist.com");
    assert.equal(actionReq.headers.origin, "https://nhavista.codexdentist.com");
    assert.equal(actionReq.headers["content-type"], "application/json");
    assert.deepEqual(actionReq.body, { clinicId: "clinic-q1", code: "P-001" });
  } finally {
    await server.close();
  }
});

test("non-200 responses throw structured no-PHI errors and never leak patient details or cookies", async () => {
  const server = await startLoopbackServer((req, res) => {
    if (req.url.includes("unauthorized")) {
      res.writeHead(401, { "content-type": "application/json" });
      res.end(
        JSON.stringify({
          error: "Session cookie secret-token-999 expired for Nguyen Van A",
          code: "session_expired",
        }),
      );
      return;
    }

    res.writeHead(500, { "content-type": "application/json" });
    res.end(
      JSON.stringify({
        error: "DB failure for patient Nguyen Thi B phone 0909123456",
        code: "unsafe code with PHI 0909123456",
      }),
    );
  });

  try {
    const runtime = loadRustApi(
      {
        CODEX_RUST_API_URL: server.baseUrl,
        CODEX_RUST_API_MODULES: "all",
      },
      { host: "nhavista.codexdentist.com" },
      { codexdentist_session: "secret-token-999" },
    );

    await assert.rejects(
      runtime.client.fetchRustWorkspace("/workspaces/unauthorized"),
      (err) => {
        assert.equal(err.name, "RustApiError");
        assert.equal(err.status, 401);
        assert.equal(err.code, "session_expired");
        assert.doesNotMatch(err.message, /Nguyen Van A|secret-token-999/);
        return true;
      },
    );

    await assert.rejects(
      runtime.client.fetchRustWorkspace("/workspaces/dashboard"),
      (err) => {
        assert.equal(err.name, "RustApiError");
        assert.equal(err.status, 500);
        assert.equal(err.code, "http_500");
        assert.doesNotMatch(err.message, /Nguyen Thi B|0909123456|secret-token-999/);
        return true;
      },
    );

    // Explicit shadow fallback allows read workspace fallback on upstream error
    const shadowRuntime = loadRustApi(
      {
        CODEX_RUST_API_URL: server.baseUrl,
        CODEX_RUST_API_MODULES: "dashboard",
        CODEX_RUST_API_SHADOW_FALLBACK: "true",
      },
      { host: "nhavista.codexdentist.com" },
      { codexdentist_session: "secret-token-999" },
    );

    const fallbackData = await shadowRuntime.workspaces.loadWorkspaceWithRustFlag(
      "dashboard",
      "/workspaces/dashboard",
      {},
      async () => ({ recovered: true }),
    );
    assert.deepEqual(fallbackData, { recovered: true });
  } finally {
    await server.close();
  }
});
