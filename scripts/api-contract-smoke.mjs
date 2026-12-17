import { request } from "playwright";

const baseUrl = process.env.API_CONTRACT_BASE_URL ?? "http://127.0.0.1:3000";
const email = process.env.API_CONTRACT_EMAIL ?? "owner@nhavista.vn";
const password = process.env.API_CONTRACT_PASSWORD ?? "CodexSmoke2026!";

let context = await request.newContext();

try {
  const loginPage = await context.get(`${baseUrl}/login`);
  const loginHtml = await loginPage.text();
  const actionName = loginHtml.match(/name="(\$ACTION_ID_[^"]+)"/)?.[1];
  assert(actionName, "login server action field is present");
  const form = new FormData();
  form.set(actionName, "");
  form.set("email", email);
  form.set("password", password);
  const loginResponse = await fetch(`${baseUrl}/login`, {
    method: "POST",
    body: form,
    redirect: "manual",
  });
  assert(loginResponse.status === 303, "login action redirects after authentication");
  const cookie = loginResponse.headers.get("set-cookie")?.split(";", 1)[0];
  assert(Boolean(cookie), "login action sets a session cookie");
  await context.dispose();
  context = await request.newContext({ extraHTTPHeaders: { cookie } });

  for (const route of [
    "/api/lab/cases",
    "/api/sterilization/cycles",
  ]) {
    const response = await context.get(`${baseUrl}${route}`);
    assert(response.status() === 200, `${route} returns 200 for an authorized session`);
    assertNoStore(response, `${route} is not cached`);
  }

  for (const [route, body] of [
    ["/api/lab/cases/api-contract-missing/status", { status: "READY" }],
    ["/api/sterilization/cycles/api-contract-missing/status", { status: "RUNNING" }],
  ]) {
    const response = await context.post(`${baseUrl}${route}`, {
      data: body,
      headers: { "content-type": "application/json", origin: baseUrl },
    });
    assert(
      [400, 404, 409, 503].includes(response.status()),
      `${route} uses a controlled status response`,
    );
    assertNoStore(response, `${route} is not cached`);
  }

  const job = await context.post(`${baseUrl}/api/jobs/patient-file-gc`, {
    data: {},
    headers: { "content-type": "application/json" },
  });
  assert(job.status() === 401, "patient-file GC rejects an unauthenticated request");

  for (const [route, body, expectedError] of [
    ["/api/lab/cases", { patientId: "" }, "csrf-origin-invalid"],
    ["/api/sterilization/cycles", { instrumentIds: [] }, "csrf-origin-invalid"],
    ["/api/sterilization/instruments", { code: "", name: "", category: "" }, "csrf-origin-invalid"],
    ["/api/integrations/bank-transfer/settings", { action: "save" }, "bank-transfer-origin-denied"],
    ["/api/integrations/bank-transfer/qr", { patientId: "", invoiceNo: "", amount: 1 }, "bank-transfer-origin-denied"],
  ]) {
    const response = await context.post(`${baseUrl}${route}`, {
      data: body,
      headers: { "content-type": "application/json" },
    });
    assert(response.status() === 403, `${route} rejects a missing Origin header`);
    const responseBody = await response.json();
    assert(responseBody.error === expectedError, `${route} reports the CSRF contract`);
  }

  console.log("ok API contract smoke");
} finally {
  await context.dispose();
}

function assert(condition, label) {
  if (!condition) throw new Error(`API contract smoke failed: ${label}`);
  console.log(`ok ${label}`);
}

function assertNoStore(response, label) {
  assert(response.headers()["cache-control"]?.includes("no-store"), label);
}
