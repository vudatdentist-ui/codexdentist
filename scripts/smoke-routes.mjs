import assert from "node:assert/strict";
import { chromium } from "playwright";
import { workspaceStories } from "../src/workspaces/workspace-story.ts";
import { assertHealthy, baseUrl, call, login } from "./api-client.mjs";

const headers = { "x-frame-options": "DENY", "x-content-type-options": "nosniff", "referrer-policy": "same-origin" };
const assertSecurityHeaders = (response, label) => {
  for (const [name, value] of Object.entries(headers)) assert.equal(response.headers.get(name), value, `${label} ${name}`);
  assert.match(response.headers.get("content-security-policy") ?? "", /frame-ancestors 'none'/, `${label} CSP`);
};
// Record screens share one title, so each also proves its own content.
const journey = ".patient-selection-notice";
const content = { journey, clinical: journey, treatment: journey, billing: ".billing-patient-worklist", patients: ".patient-layout" };
const titleOf = (route) => Object.values(workspaceStories[["clinical", "treatment"].includes(route) ? "journey" : route].title);

await assertHealthy();
for (const path of ["/login", "/api/v1/health", "/dashboard"]) assertSecurityHeaders(await call(path), path);
const cookie = await login("owner@nhavista.vn");

const browser = await chromium.launch();
try {
  const context = await browser.newContext({ locale: "vi-VN", timezoneId: "Asia/Ho_Chi_Minh" });
  const [name, value] = cookie.split(/=(.*)/s);
  await context.addCookies([{ name, value, url: baseUrl }]);
  const routes = Object.keys(workspaceStories);
  await Promise.all([0, 1, 2, 3].map(async (worker) => {
    const page = await context.newPage();
    const errors = [];
    page.on("pageerror", (error) => errors.push(error.message));
    page.on("response", (response) => { if (response.status() >= 400) errors.push(`${response.status()} ${new URL(response.url()).pathname}`); });
    for (const route of routes.filter((_, index) => index % 4 === worker)) {
      await page.goto(`${baseUrl}/${route}`);
      const heading = page.locator("h1").first();
      await heading.waitFor();
      if (content[route]) await page.locator(content[route]).first().waitFor();
      await page.waitForLoadState("networkidle");
      const text = await heading.innerText();
      assert.ok(titleOf(route).some((title) => text.includes(title)), `/${route} heading is "${text}"`);
      assert.deepEqual(errors, [], `/${route} loads without errors`);
      console.log(`ok /${route}`);
    }
  }));
} finally {
  await browser.close();
}

const billing = await call("/billing/export", { cookie });
assert.match(billing.text, /invoice_no/);
assertSecurityHeaders(billing, "/billing/export");
const invoiceNo = billing.text.split(/\r?\n/)[1]?.split(",")[0]?.replace(/^"|"$/g, "");
if (invoiceNo) assert.equal((await call(`/api/v1/billing/print/${encodeURIComponent(invoiceNo)}`, { cookie })).json?.id, invoiceNo);
for (const [path, column] of [["/settings/source-commission-export", "commission_amount"], ["/staff/payroll-policy-export", "scope_key"]]) {
  const file = await call(path, { cookie });
  assert.equal(file.status, 200, path);
  assert.ok(file.text.includes(column), `${path} has its header row`);
  assertSecurityHeaders(file, path);
}
console.log("ok exports");
