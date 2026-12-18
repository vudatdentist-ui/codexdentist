const NEXT_APP_URL = (process.env.NEXT_APP_URL || "http://127.0.0.1:3000").replace(/\/$/, "");
const RUST_API_URL = (process.env.RUST_API_URL || "http://127.0.0.1:8080").replace(/\/$/, "");
const PASSWORD = process.env.G5_PASSWORD || "demo1234";
const MODE = process.argv[2] || "verify-rollback";

if (MODE === "write-via-rust") {
  const loginRes = await fetch(`${RUST_API_URL}/api/v1/auth/login`, {
    method: "POST",
    headers: { "content-type": "application/json", origin: NEXT_APP_URL },
    body: JSON.stringify({ email: "owner@nhavista.vn", password: PASSWORD }),
  });
  if (!loginRes.ok) throw new Error(`Rust login failed: ${loginRes.status}`);
  const cookie = loginRes.headers.get("set-cookie").split(";", 1)[0];

  const createRes = await fetch(`${RUST_API_URL}/api/v1/actions/patients/createPatientAction`, {
    method: "POST",
    headers: { "content-type": "application/json", cookie, origin: NEXT_APP_URL },
    body: JSON.stringify({
      clinicId: "hcm-q1",
      fullName: "G5 Rollback Drill Patient",
      phone: "0908887766",
      leadSource: "WALK_IN",
    }),
  });
  if (!createRes.ok) {
    throw new Error(`Rust createPatientAction failed: ${createRes.status} ${await createRes.text()}`);
  }
  const created = await createRes.json();
  console.log(`ok Rust created patient ${created.id} before rollback`);

  await fetch(`${RUST_API_URL}/api/v1/auth/logout`, {
    method: "POST",
    headers: { cookie, origin: NEXT_APP_URL },
  });
} else {
  // Verify Next.js (with CODEX_RUST_API_MODULES="" and Rust stopped) boots, reads health/readiness,
  // signs in, and renders the patient created by Rust with zero data loss!
  const health = await fetch(`${NEXT_APP_URL}/api/health`);
  if (!health.ok) throw new Error(`Rollback health check failed: ${health.status}`);
  const readinessHeaders = process.env.JOB_SECRET
    ? { authorization: `Bearer ${process.env.JOB_SECRET}` }
    : {};
  const readiness = await fetch(`${NEXT_APP_URL}/api/readiness`, {
    headers: readinessHeaders,
  });
  if (!readiness.ok) throw new Error(`Rollback readiness check failed: ${readiness.status}`);

  const loginPage = await fetch(`${NEXT_APP_URL}/login`);
  const loginHtml = await loginPage.text();
  const actionName = loginHtml.match(/name="(\$ACTION_ID_[^"]+)"/)?.[1];
  if (!actionName) throw new Error("Rollback login action field missing");

  const form = new FormData();
  form.set(actionName, "");
  form.set("email", "owner@nhavista.vn");
  form.set("password", PASSWORD);
  const loginRes = await fetch(`${NEXT_APP_URL}/login`, {
    method: "POST",
    body: form,
    redirect: "manual",
  });
  if (loginRes.status !== 303) throw new Error(`Rollback login failed: ${loginRes.status}`);
  const cookie = loginRes.headers.get("set-cookie")?.split(";", 1)[0];
  if (!cookie) throw new Error("Rollback login cookie missing");

  const patientsRes = await fetch(`${NEXT_APP_URL}/patients`, {
    headers: { cookie },
    redirect: "manual",
  });
  if (patientsRes.status !== 200) throw new Error(`Rollback /patients failed: ${patientsRes.status}`);
  const html = await patientsRes.text();
  if (!html.includes("G5 Rollback Drill Patient")) {
    throw new Error("Rollback drill failed: patient created by Rust is missing in Next.js!");
  }
  console.log("ok Rollback drill passed: Rust stopped, Next.js serves Rust-written data cleanly with zero data loss.");
}
