import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { pbkdf2Sync, randomUUID } from "node:crypto";
import { setTimeout as delay } from "node:timers/promises";
import pg from "pg";
import { chromium } from "playwright";

const connectionString = process.env.DATABASE_URL;
const url = new URL(connectionString);
assert.equal(url.hostname, "127.0.0.1");
assert.equal(url.pathname, "/p1_core");
const db = new pg.Client({ connectionString });
await db.connect();
const suffix = randomUUID();
const email = suffix + "@example.test";
const password = randomUUID();
const salt = randomUUID();
const hash = ["pbkdf2_sha256", 310000, salt, pbkdf2Sync(password, salt, 310000, 32, "sha256").toString("hex")].join("$");
const origin = "http://localhost:18215";
const secret = randomUUID();
const app = spawn(process.env.TEST_RUST_BINARY || "./rust-api/target/release/codexdentist-api", [], {
  stdio: "inherit",
  env: { ...process.env, NODE_ENV: "test", RUST_ENV: "test", APP_BASE_URL: origin, APP_ROOT_DOMAIN: "localhost",
    BIND_ADDR: "127.0.0.1:18215", STATIC_UI_DIR: "./dist", SESSION_COOKIE_SECURE: "false",
    JOB_SECRET: secret, AUTH_SECRET: randomUUID() },
});
let browser, page;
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
  const dentist = randomUUID();
  await db.query(`INSERT INTO "User"(id,"organizationId",email,"fullName","passwordHash",role,"updatedAt")
    VALUES($1,$2,$3,'Doctor',$4,'DENTIST',now())`,[dentist,suffix,dentist+'@example.test',hash]);
  await db.query('INSERT INTO "UserClinic"("userId","clinicId") VALUES($1,$2),($2,$2)',[dentist,suffix]);
  await db.query(`INSERT INTO "ServiceCatalogItem"(id,"organizationId",code,name,"defaultPrice","updatedAt")
    VALUES($1,$1,'P1','Grouped service',2000000,now())`,[suffix]);
  await db.query(`INSERT INTO "UserRoleAssignment"(id,"organizationId","userId","clinicId",role,"updatedAt")
    VALUES($1,$2,$1,$2,'DENTIST',now()),($2,$2,$2,NULL,'OWNER',now())`,[dentist,suffix]);
  const day = n => new Date(Date.now()+86400000*n).toISOString().slice(0,10);
  const start = day(2)+'T02:00:00.000Z', end = day(2)+'T02:30:00.000Z';
  await db.query(`INSERT INTO "Appointment"(id,"clinicId","patientId","providerId","startsAt","endsAt",reason,status,"updatedAt")
    VALUES ($1,$1,$1,$2,$3,$4,'Test','CONFIRMED',now()),($5,$1,$1,$2,$6,$7,'Busy','CONFIRMED',now())`,
    [suffix,dentist,start,end,randomUUID(),day(3)+'T03:00:00Z',day(3)+'T03:30:00Z']);
  browser = await chromium.launch();
  page = await browser.newPage({timezoneId:"Asia/Ho_Chi_Minh"});
  page.setDefaultTimeout(7500);
  page.on("response",r=>{if(r.status()>=400) console.log(r.status(),new URL(r.url()).pathname);});
  page.on("pageerror",err=>console.error(err.message));
  const post = async (action,data,status=200) => {
    const response = await page.request.post(origin+"/api/v1/actions/"+action,{headers:{Origin:origin},data});
    const body = await response.json();
    assert.equal(response.status(),status,action+" "+JSON.stringify(body));
    return body;
  };
  const query = async sql => (await db.query(sql,[suffix])).rows;
  const submit = async (selector,action) => {
    const done = page.waitForResponse(r=>r.url().endsWith("/"+action) && r.request().method()==="POST");
    await page.locator(selector+" button[type=submit]").click();
    const response = await done;
    assert.ok(response.ok(),await response.text());
    return response.request().postDataJSON();
  };
  await page.goto(origin+"/login",{waitUntil:"networkidle"});
  await page.locator('input[name=email]').first().fill(email);
  await page.locator('input[name=password]').fill(password);
  await page.locator("button[type=submit]").first().click();
  await page.waitForURL("**/dashboard");
  const move = "schedule/rescheduleAppointmentAction";
  const original = {appointmentId:suffix,expectedStartsAt:start,expectedEndsAt:end,date:day(3),startTime:"10:00",duration:30};
  await post(move,original,409);
  await page.goto(origin+"/schedule?date="+day(2));
  await page.locator(`[data-person="${suffix}"]`).click();
  await page.getByRole("button",{name:/Dời lịch|Reschedule/}).first().click();
  const modal = ".appointment-reschedule-modal";
  await page.locator(modal+" input[name=date]").fill(day(3));
  await page.locator(modal+" input[name=startTime]").fill("11:00");
  if(process.env.QA_OUTPUT) {
    for(const width of [1366,390]) {
      await page.setViewportSize({width,height:800});
      await page.screenshot({path:process.env.QA_OUTPUT+"/schedule-"+width+".png"});
    }
    await page.setViewportSize({width:1366,height:820});
  }
  await submit(modal,move);
  await page.waitForURL(u=>u.searchParams.get("date")===day(3));
  const [moved] = await query('SELECT "providerId","startsAt" AT TIME ZONE \'UTC\' as "startsAt" FROM "Appointment"  WHERE id=$1');
  assert.equal(moved.startsAt.toISOString(),day(3)+"T04:00:00.000Z");
  assert.equal(moved.providerId,dentist);
  await post(move,{...original,startTime:"12:00"},409);
  console.log("PASS reschedule, overlap and stale writes");
  await db.query(`INSERT INTO "PatientJourneyState"(id,"organizationId","clinicId","patientId","odontogramTeeth","updatedAt")
    VALUES($1,$1,$1,$1,ARRAY['R16','R17'],now())`,[suffix]);
  const journey = origin+"/journey?patientId="+suffix;
  await page.goto(journey);
  const noteForm = "form:has(textarea[name=subjective])";
  for (const [name,value] of Object.entries({subjective:"Exam",assessment:"Assessment",treatmentGoal:"Goal",treatmentPlan:"Plan"}))
    await page.locator(noteForm+" textarea[name="+name+"]").fill(value);
  await submit(noteForm,"clinical/createClinicalNoteAction");
  await page.waitForURL("**/*clinical-created*");
  const [state] = await query('SELECT * FROM "PatientJourneyState" WHERE "patientId"=$1');
  assert.equal(state.treatmentPlan,"Plan");
  assert.equal(state.treatmentGoal,"Goal");
  console.log("PASS clinical intake",state.odontogramTeeth);
  await page.goto(journey);
  const openTab = anchor => page.locator('.record-section-nav a[href="#'+anchor+'"]').click();
  await openTab("chart-odontogram");
  const face = page.locator('path[role=button][aria-label^="Răng 16, mặt"]').first();
  await face.waitFor();
  const saved = page.waitForResponse(r=>r.url().endsWith("/savePatientOdontogramAction"));
  await face.click();
  const result = await saved;
  assert.ok(result.ok(),await result.text());
  await page.reload();
  await face.waitFor();
  assert.notEqual(await face.getAttribute("fill"),"#ffffff");
  console.log("PASS odontogram",await page.locator(".arch-target-row").innerText());
  const saveChart = "journey-odontogram/savePatientOdontogramAction";
  const initial = result.request().postDataJSON();
  await post(saveChart,initial,409);
  for(const label of ["Tình trạng hiện tại","Kết quả kỳ vọng"]) {
    await page.locator(".odontogram-stage-step button").filter({hasText:label}).click();
    await page.locator('path[role=button][aria-label^="Răng 17, mặt"]').first().click();
  }
  await page.waitForResponse(r=>r.url().endsWith(saveChart)&&r.request().postDataJSON().stage==="EXPECTED");
  const [chart] = await query('SELECT * FROM "PatientOdontogram" WHERE "patientId"=$1');
  assert.equal(chart.currentRevision,2);
  assert.equal(chart.expectedRevision,1);
  assert.deepEqual(chart.initialSnapshot,initial.data);
  await page.goto(journey);
  await openTab("chart-odontogram");
  await page.locator(".arch-target-row button").filter({hasText:/nhóm răng/i}).click();
  await page.locator(".odontogram-planner select").selectOption(suffix);
  const created = await submit(".odontogram-planner","journey/createJourneyTreatmentServicesAction");
  assert.deepEqual(created.targets,["R16, R17"]);
  const services = await query('SELECT * FROM "TreatmentService" WHERE "patientId"=$1');
  assert.equal(services.length,1);
  assert.equal(Number(services[0].finalPrice),2000000);
  const treatmentServiceId = services[0].id;
  await post("journey/recordJourneyServiceProgressAction",{treatmentServiceId,performedById:dentist,toProgressPercent:50});
  const receipt = await post("billing/recordServiceReceiptAndInvoiceAction",{treatmentServiceId,amount:500000,method:"cash"});
  assert.ok(receipt.invoiceNo);
  const refund = {invoiceNo:receipt.invoiceNo,amount:100000,method:"cash",idempotencyKey:randomUUID()};
  for(const repeat of [false,true]){
    const result = await post("billing/recordInvoiceRefundAction",refund);
    assert.equal(result.idempotentReplay,repeat);
  }
  const patients = await (await page.request.get(origin+"/api/v1/workspaces/patients?includeAmountDue=true")).json();
  assert.equal(patients.amountDueByPatient[suffix],1600000);
  console.log("PASS grouped service, progress, receipt, invoice, refund and replay");
  // end
} catch (error) {
  if (page) console.error((await page.locator('body').innerText()).slice(-600));
  throw error;
} finally {
  await browser?.close();
  app.kill();
  await db.end();
}
