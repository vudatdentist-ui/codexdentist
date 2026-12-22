import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { pbkdf2Sync, randomUUID } from "node:crypto";
import { setTimeout as delay } from "node:timers/promises";
import pg from "pg";
import { chromium } from "playwright";

assert.equal(process.env.NODE_ENV, "test");
const connectionString = process.env.DATABASE_URL;
const url = new URL(connectionString);
assert.equal(url.hostname, "127.0.0.1");
assert.equal(url.pathname, "/p4_test");
const db = new pg.Client({ connectionString });
await db.connect();
const origin = "http://localhost:18217";
const app = spawn(process.env.TEST_RUST_BINARY || "./rust-api/target/release/codexdentist-api", [], {
  stdio: "inherit",
  env: { ...process.env, RUST_ENV: "test", APP_BASE_URL: origin, APP_ROOT_DOMAIN: "localhost",
    BIND_ADDR: "127.0.0.1:18217", STATIC_UI_DIR: "./dist", SESSION_COOKIE_SECURE: "false",
    JOB_SECRET: randomUUID(), AUTH_SECRET: randomUUID() },
});
let browser;
try {
  for (let n = 0; n < 80; n++) {
    if (app.exitCode !== null) throw Error("Rust exited " + app.exitCode);
    if (await fetch(origin + "/api/v1/health").then(r => r.ok).catch(() => false)) break;
    await delay(100);
  }
  browser = await chromium.launch();
  await exercise("OWNER");
  await exercise("DENTIST");
} finally {
  await browser?.close();
  app.kill();
  await db.end();
}

async function exercise(role) {
  const id = randomUUID(), email = id + "@example.test", password = randomUUID(), salt = randomUUID();
  const hash = ["pbkdf2_sha256", 310000, salt, pbkdf2Sync(password, salt, 310000, 32, "sha256").toString("hex")].join("$");
  await db.query(`INSERT INTO "Organization"(id,name,"updatedAt") VALUES($1,'Dental QA',now())`,[id]);
  await db.query(`INSERT INTO "Clinic"(id,"organizationId",name,city,address,"updatedAt") VALUES($1,$1,'Hà Nội','HN','Test',now())`,[id]);
  await db.query(`INSERT INTO "User"(id,"organizationId",email,"fullName","passwordHash",role,"updatedAt") VALUES($1,$1,$2,'Test Staff',$3,$4,now())`,[id,email,hash,role]);
  await db.query(`INSERT INTO "UserClinic"("userId","clinicId") VALUES($1,$1)`,[id]);
  await db.query(`INSERT INTO "UserRoleAssignment"(id,"organizationId","userId",role,"updatedAt") VALUES($1,$1,$1,$2,now())`,[id,role]);
  await db.query(`INSERT INTO "Patient"(id,"organizationId","clinicId","fullName",phone,"updatedAt") VALUES($1,$1,$1,'Private Patient','000',now())`,[id]);
  await db.query(`INSERT INTO "Appointment"(id,"clinicId","patientId","providerId","startsAt","endsAt",reason,status,"updatedAt")
    VALUES($1,$1,$1,$1,now()+interval '2 hours',now()+interval '3 hours','Private reason','REQUESTED',now())`,[id]);
  const page = await browser.newPage({ timezoneId: "Asia/Ho_Chi_Minh" });
  page.setDefaultTimeout(8000);
  const errors = [];
  page.on("pageerror", e => errors.push(e.message));
  page.on("pageerror", e => console.error(e.message));
  await page.goto(origin + "/login", {waitUntil:"networkidle"});
  await page.locator("input[name=email]").first().fill(email);
  await page.locator("input[name=password]").fill(password);
  await page.locator("button[type=submit]").first().click();
  await page.waitForURL(role === "OWNER" ? "**/dashboard" : "**/schedule");
  const panel = page.locator(".ai-native-assistant");
  const posts = [];
  page.on("request", r => {
    if (r.method() === "POST") posts.push(new URL(r.url()).pathname);
    if (new URL(r.url()).origin !== origin) errors.push("external request");
  });
  await panel.locator("summary").click();
  if (role === "DENTIST") {
    assert.equal(await panel.locator("a[href='/billing'],a[href='/inventory'],form,.workspace-text-button").count(), 0);
    await panel.locator("input[type=search]").fill("cong no");
    assert.equal(await panel.locator("a").count(), 0);
    await page.locator(".language-switch").getByText("EN",{exact:true}).click();
    await page.getByText("Operations assistant",{exact:false}).waitFor();
    await panel.locator("summary").click();
    await panel.locator("input[type=search]").fill("Pending appointment requests?");
    await panel.locator("a[href='/schedule']").waitFor();
    assert.equal(await panel.locator(".workspace-text-button").count(),0);
    assert.doesNotMatch(await panel.innerText(),/Private/);
    const deny = await page.request.post(origin+"/api/v1/actions/dashboard/createWorkItemAction", {headers:{Origin:origin}, data:{title:"Unauthorized",clinicId:id}});
    assert.equal(deny.status(),403);
    assert.equal((await db.query('SELECT id FROM "WorkItem" WHERE "organizationId"=$1',[id])).rowCount,0);
    assert.deepEqual(errors,[]);
    console.log("PASS dentist scope, EN, forbidden assignment and no writes");
    return;
  }
  for (const chip of await panel.locator(".ai-native-topics button").all()) {
    await chip.click();
    assert.equal(await panel.locator("a").count(), 1, await chip.innerText());
  }
  await panel.locator("input[type=search]").fill("co bao nhieu lich hen cho xac nhan");
  assert.match(await panel.innerText(), /1 mục trong hộp việc/);
  assert.doesNotMatch(await panel.innerText(), /Private/);
  await panel.locator(".workspace-text-button").click();
  await panel.locator(".secondary-button").click();
  assert.equal(await panel.locator("form").count(), 0);
  await panel.locator("a").click();
  await page.waitForURL("**/schedule");
  await page.locator("h1").filter({hasText:"Lịch hẹn"}).waitFor();
  await panel.locator("summary").click();
  await panel.locator("input[type=search]").fill("lich hen");
  await panel.locator(".workspace-text-button").click();
  const form = panel.locator("form");
  await form.locator("select[name=assignedToId]").selectOption(id);
  await form.locator("input[name=dueAt]").fill(new Date(Date.now()+86400000).toISOString().slice(0,10));
  for (const width of [1440,390,320]) {
    await page.setViewportSize({width,height:980});
    await page.evaluate(() => document.fonts.ready);
    if (process.env.QA_OUTPUT) await panel.screenshot({path:process.env.QA_OUTPUT + "/assistant-" + width + ".png"});
    assert.ok(await panel.evaluate(el => el.scrollWidth <= el.clientWidth + 1), "overflow " + width);
  }
  assert.deepEqual(posts, []);
  const response = page.waitForResponse(r => r.url().endsWith("/createWorkItemAction"));
  await form.locator("button[type=submit]").click();
  assert.ok((await response).ok());
  await page.waitForURL("**/dashboard?notice=task-created");
  await page.getByText("Đã giao công việc.").waitFor();
  const {rows} = await db.query('SELECT * FROM "WorkItem" WHERE "organizationId"=$1',[id]);
  assert.equal(rows.length, 1);
  assert.equal(rows[0].clinicId, id);
  assert.equal(rows[0].assignedToId, id);
  assert.equal(rows[0].patientId, null);
  assert.match(rows[0].title, /đặt lịch/);
  assert.match(rows[0].detail, /giờ trống/);
  assert.deepEqual(posts, ["/api/v1/actions/dashboard/createWorkItemAction"]);
  for (const [route, question] of [["/lab", "labo"], ["/sterilization", "tiệt trùng"]]) {
    await page.goto(origin + route, {waitUntil: "networkidle"});
    await panel.locator("summary").click();
    await panel.locator("input[type=search]").fill(question);
    assert.match(await panel.innerText(), /0 mục trên trang này/);
    await panel.locator("input[type=search]").fill("lich hen");
    assert.match(await panel.innerText(), /1 mục trong hộp việc/);
  }
  assert.deepEqual(posts.slice(1), ["/api/v1/lab/patients"]);
  assert.deepEqual(errors, []);
  console.log("PASS cross-workspace intent, privacy, discard, responsive layout, confirmed assignment");
}
