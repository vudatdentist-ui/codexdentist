import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createHmac, pbkdf2Sync, randomUUID } from "node:crypto";
import { createServer } from "node:http";
import { once } from "node:events";
import { setTimeout as delay } from "node:timers/promises";
import pg from "pg";
import { chromium } from "playwright";

const connectionString = process.env.DATABASE_URL;
const url = new URL(connectionString);
assert.equal(url.hostname, "127.0.0.1");
assert.ok(url.pathname === "/mfa_p0" || (process.env.CI === "true" && url.pathname === "/codexdentist"));
const db = new pg.Client({ connectionString });
await db.connect();
const suffix = randomUUID();
const email = suffix + "@example.test";
const password = randomUUID();
const salt = randomUUID();
const hash = ["pbkdf2_sha256", 310000, salt, pbkdf2Sync(password, salt, 310000, 32, "sha256").toString("hex")].join("$");
const origin = "http://localhost:18214";
const secret = randomUUID();
const messages = [];
const gateway = createServer(async (req, res) => {
  const chunks = [];
  for await (const chunk of req) chunks.push(chunk);
  const body = Buffer.concat(chunks);
  const item = JSON.parse(body);
  assert.equal(req.url, "/v1/deliver");
  assert.equal(req.headers["idempotency-key"], "notification/" + item.id);
  const signature = createHmac("sha256", secret)
    .update(req.headers["x-codexdentist-timestamp"] + "\nPOST\n/v1/deliver\nnotification/" + item.id + "\n")
    .update(body).digest("hex");
  assert.equal(req.headers["x-codexdentist-signature"], signature);
  messages.push(item);
  res.end(JSON.stringify({ id: item.id, organizationId: item.organizationId, state: "SENT" }));
});
gateway.listen(0, "127.0.0.1");
await once(gateway, "listening");
const app = spawn(process.env.TEST_RUST_BINARY || "./rust-api/target/release/codexdentist-api", [], {
  stdio: "inherit",
  env: { ...process.env, NODE_ENV: "test", RUST_ENV: "test", APP_BASE_URL: origin, APP_ROOT_DOMAIN: "localhost",
    BIND_ADDR: "127.0.0.1:18214", STATIC_UI_DIR: "./dist", SESSION_COOKIE_SECURE: "false",
    JOB_SECRET: secret, AUTH_SECRET: randomUUID(), NOTIFICATION_DELIVERY_MODE: "owned-mail",
    OWNED_MAIL_CA_FILE: "", OWNED_MAIL_SIGNING_SECRET: secret, OWNED_MAIL_FROM: "local@example.test",
    OWNED_MAIL_BASE_URL: "http://127.0.0.1:" + gateway.address().port },
});
let browser;
const loginPath = "/api/v1/actions/login/loginAction";
const api = (path, payload, headers = {}) => fetch(origin + path, {
  method: "POST", headers: { "Content-Type": "application/json", Origin: origin, ...headers }, body: JSON.stringify(payload),
});
try {
  for (let n = 0; n < 100; n++) {
    if (app.exitCode !== null) throw Error("Rust exited " + app.exitCode);
    if (await fetch(origin + "/api/v1/health").then(r => r.ok).catch(() => false)) break;
    await delay(100);
  }
  await db.query('INSERT INTO "Organization"(id,name,"updatedAt") VALUES($1,\'Test\',now())',[suffix]);
  await db.query('INSERT INTO "Clinic"(id,"organizationId",name,city,address,"updatedAt") VALUES($1,$1,\'Test\',\'HN\',\'Test\',now())',[suffix]);
  await db.query('INSERT INTO "User"(id,"organizationId",email,"fullName","passwordHash",role,"updatedAt") VALUES($1,$1,$2,\'Test\',$3,\'OWNER\',now())',[suffix,email,hash]);
  await db.query('INSERT INTO "Patient"(id,"organizationId","clinicId",email,"fullName",phone,"updatedAt") VALUES($1,$1,$1,$2,\'Test\',\'000\',now())',[suffix,email]);
  await db.query(`INSERT INTO "Appointment"(id,"clinicId","patientId","providerId","startsAt","endsAt",reason,status,"updatedAt")
    SELECT $1||i::text,$1,$1,$1,(now() at time zone 'UTC')+offsets,(now() at time zone 'UTC')+offsets+interval '30 minutes','PRIVATE',
    CASE WHEN i=2 THEN 'CANCELLED' ELSE 'CONFIRMED' END::"AppointmentStatus",now()
    FROM (VALUES(1,interval '23 hours 55 minutes'),(2,interval '23 hours 40 minutes'),(3,interval '25 hours')) v(i,offsets)`,[suffix]);
  browser = await chromium.launch();
  const context = await browser.newContext();
  const page = await context.newPage();
  page.setDefaultTimeout(24000);
  page.on("requestfailed", r=>console.log(r.url(),r.failure()));
  page.on("console",m=>console.log(m.type(),m.text().slice(0,130)));
  page.on("request", r=>{if(r.method()==="POST")console.log("POST", r.url());});
  page.on("pageerror", e => console.error(e.message));
  page.on("response", r => { if (r.status()>=400) console.log(r.status(),new URL(r.url()).pathname); });
  const cdp = await context.newCDPSession(page);
  await cdp.send("WebAuthn.enable");
  await cdp.send("WebAuthn.addVirtualAuthenticator", { options: {
    protocol:"ctap2", transport:"internal", hasResidentKey:true,hasUserVerification:true,isUserVerified:true,automaticPresenceSimulation:true,
  }});
  async function login() {
    await page.goto(origin+"/login");
    await page.locator('input[name=email]').first().fill(email);
    await page.locator('input[name=password]').fill(password);
    console.log(await page.locator("form").first().evaluate(f=>[f.checkValidity(), ...Array.from(f.elements).map(i=>[i.name,i.type,i.value.length,i.validationMessage])]));
    await page.locator("button[type=submit]").first().click();
    console.log(await page.locator("form").first().evaluate(f=>f.checkValidity()).catch(()=>null));
    await page.waitForURL("**/dashboard",{timeout:6000}).catch(async e=>{console.log(page.url(),(await page.locator("body").innerText()).slice(0,260));throw e;});
    await page.locator(".workspace-account summary").waitFor();
  }
  async function manage() {
    await page.locator(".workspace-account summary").click();
    await page.locator(".workspace-account-menu button").first().click();
    await page.locator("dialog[open] input[type=password]").fill(password);
  }
  await login();
  await manage();
  await page.locator("dialog[open] button.primary-button").click();
  await page.locator("dialog[open] button[name=remove]").waitFor();
  const session = (await context.cookies()).find(c=>c.name==="codexdentist_session");
  const consent = async status => {
    const res=await api("/api/v1/actions/patients/updatePatientConsentAction",{patientId:suffix,reminderEmail:email,status},{Cookie:session.name+"="+session.value});
    assert.equal(res.status,200);
  };
  const job = async () => {
    const res = await api("/api/v1/jobs/notifications",{remindersOnly:true},{"x-job-secret":secret});
    assert.equal(res.status,200);
    return res.json();
  };
  assert.equal((await api("/api/v1/jobs/notifications",{remindersOnly:true})).status,401);
  assert.equal((await job()).generated,0);
  await consent("GRANTED");
  const results=await Promise.all([job(),job()]);
  assert.equal(results.reduce((n,r)=>n+r.generated,0),1);
  assert.equal(results.reduce((n,r)=>n+r.sent,0),1);
  assert.equal(messages.length,1);
  assert.equal(messages[0].recipient,email);
  assert.ok(!messages[0].body.includes("PRIVATE") && messages[0].body.includes("giờ Việt Nam"));
  assert.equal((await job()).generated,0);
  await db.query(`UPDATE "Appointment" SET "startsAt"="startsAt"-interval '5 minutes' WHERE id=$1`,[suffix+"1"]);
  await consent("REVOKED");
  assert.equal((await job()).generated,0);
  assert.equal(messages.length,1);
  console.log("Signed loopback delivery, opt-in, scheduling, concurrent claims and revocation passed");
  await context.clearCookies();
  const first=await api(loginPath,{email,password});
  assert.equal(first.status,401);
  assert.equal((await first.json()).error,"passkey_required");
  assert.ok(!first.headers.get("set-cookie").includes("codexdentist_session="));
  assert.equal((await api(loginPath,{email,password},{Origin:"https://other.invalid"})).status,403);
  let proof, cookie;
  await page.route("**"+loginPath, async route=>{
    const req=route.request();
    if(req.postDataJSON().assertion) {
      proof=req.postDataJSON();
      cookie=(await req.allHeaders()).cookie;
    }
    await route.continue();
  });
  await login();
  assert.ok(proof && cookie);
  assert.equal((await api(loginPath,proof,{Cookie:cookie})).status,401);
  await manage();
  page.once("dialog", d=>d.accept());
  await page.locator("dialog[open] button[name=remove]").click();
  await page.locator("dialog[open] button[name=remove]").waitFor({state:"detached"});
  assert.equal((await api(loginPath,{email,password})).status,200);
  console.log("SPA passkey enrollment, second factor, wrong origin, replay rejection and verified removal passed");
} finally {
  await browser?.close();
  app.kill();
  gateway.close();
  await db.end();
}
