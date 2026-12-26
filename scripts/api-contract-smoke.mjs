import assert from "node:assert/strict";
import { assertHealthy, call, login, tryLogin } from "./api-client.mjs";

await assertHealthy();
const signedIn = await tryLogin("owner@nhavista.vn");
assert.equal(signedIn.status, 200, "login answers 200");
assert.match(signedIn.setCookie, /HttpOnly/i, "the session cookie is not readable by scripts");
const cookie = await login("owner@nhavista.vn");
const noStore = (result, label) => assert.match(result.headers.get("cache-control") ?? "", /no-store/, `${label} is not cached`);

for (const route of ["/api/v1/lab/cases", "/api/v1/sterilization/cycles"]) {
  const result = await call(route, { cookie });
  assert.equal(result.status, 200, `${route} answers an authorized session`);
  noStore(result, route);
  assert.equal((await call(route)).status, 401, `${route} needs a session`);
}
console.log("ok operation lists");

for (const [route, body] of [
  ["/api/v1/lab/cases/api-contract-missing/status", { status: "READY" }],
  ["/api/v1/sterilization/cycles/api-contract-missing/status", { status: "RUNNING" }],
]) {
  const result = await call(route, { method: "POST", cookie, body });
  assert.ok([400, 404, 409, 422].includes(result.status), `${route} controls an unknown record, got ${result.status}`);
  noStore(result, route);
}
console.log("ok unknown records");

for (const job of ["notifications", "recalls", "patient-file-gc", "demo-cleanup"]) {
  for (const headers of [{}, { "x-job-secret": "wrong" }]) {
    assert.equal((await call(`/api/v1/jobs/${job}`, { method: "POST", body: {}, headers })).status, 401, `job ${job} needs its secret`);
  }
}
console.log("ok jobs refuse a missing or wrong secret");

for (const [route, body] of [
  ["/api/v1/lab/cases", { patientId: "" }],
  ["/api/v1/sterilization/cycles", { instrumentIds: [] }],
  ["/api/v1/sterilization/instruments", { code: "", name: "", category: "" }],
  ["/api/v1/integrations/bank-transfer/settings", { action: "save" }],
  ["/api/v1/integrations/bank-transfer/qr", { patientId: "", invoiceNo: "", amount: 1 }],
  ["/api/v1/actions/patients/createPatientAction", {}],
]) {
  for (const origin of ["", "https://attacker.example"]) {
    const result = await call(route, { method: "POST", cookie, body, headers: { origin } });
    assert.equal(result.status, 403, `${route} refuses origin "${origin}", got ${result.status}`);
  }
}
console.log("ok cross-site writes are refused");

assert.equal((await call("/api/v1/does-not-exist", { cookie })).status, 404);
console.log("ok API contract smoke");
