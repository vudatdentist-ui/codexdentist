// Bank transfer in the real app: the owner saves an account in Settings, billing staff
// create a code for an open invoice. Nothing leaves the clinic's own server.
import assert from "node:assert/strict";
import { mkdirSync } from "node:fs";
import { chromium } from "playwright";
import { act, baseUrl } from "./api-client.mjs";
import { createTestClinic, openTestDatabase } from "./test-clinic.mjs";

const out = "output/bank-transfer-qa";
mkdirSync(out, { recursive: true });
const prisma = await openTestDatabase();
const browser = await chromium.launch();
try {
  const clinic = await createTestClinic(prisma, "bank");
  const patient = await clinic.addPatient();
  const other = await clinic.addPatient();
  for (const { id } of [patient, other]) await act(clinic.owner.cookie, "billing/createInvoiceAction", { patientId: id, amount: 150000, dueDate: "2033-01-01" });
  const invoice = await prisma.invoice.findFirstOrThrow({ where: { patientId: patient.id } });

  const context = await browser.newContext({ reducedMotion: "reduce" });
  const [name, value] = clinic.owner.cookie.split(/=(.*)/s);
  await context.addCookies([{ name, value, url: baseUrl }]);
  const page = await context.newPage();
  page.setDefaultTimeout(20_000);
  const errors = [], external = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("request", (request) => { if (!/^(data|blob):/.test(request.url()) && !request.url().startsWith(baseUrl)) external.push(request.url()); });
  const capture = async (title) => {
    for (const width of [1440, 390, 320]) {
      await page.setViewportSize({ width, height: 900 });
      await page.screenshot({ path: `${out}/${title}-${width}.png` });
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 2), `${title} fits ${width}px`);
    }
    await page.setViewportSize({ width: 1440, height: 900 });
  };

  await page.goto(`${baseUrl}/settings?section=providers`, { waitUntil: "networkidle" });
  const bin = page.getByLabel("Mã BIN ngân hàng (6 chữ số)");
  const account = page.getByLabel("Số tài khoản", { exact: true });
  const save = page.getByRole("button", { name: "Lưu tài khoản", exact: true });
  await bin.waitFor();
  assert.equal(await account.inputValue(), "");
  assert.equal(await save.isDisabled(), true, "an account must be confirmed first");
  await bin.scrollIntoViewIfNeeded();
  await capture("settings-empty");
  await bin.fill("970436");
  await account.fill("000000000000");
  await page.getByLabel("Tên người nhận theo ngân hàng").fill("SYNTHETIC TEST ONLY");
  await page.getByRole("checkbox", { name: /Tôi đã đối chiếu/ }).check();
  await save.click();
  await page.getByRole("status").filter({ hasText: "chưa được xác minh tự động" }).waitFor();
  assert.equal(await account.inputValue(), "", "a saved account is not shown again");

  const openInvoice = async (patientId) => {
    await page.goto(`${baseUrl}/billing?patientId=${patientId}`, { waitUntil: "networkidle" });
    await page.getByRole("tab", { name: /^Hóa đơn/ }).click();
    await page.getByRole("button", { name: "QR chuyển khoản", exact: true }).first().click();
  };
  const create = page.getByRole("button", { name: "Tạo QR chuyển khoản", exact: true });
  const code = page.locator('img[src^="data:image/png;base64,"]');
  await openInvoice(patient.id);
  await create.first().scrollIntoViewIfNeeded();
  await create.first().click();
  await page.getByRole("status").filter({ hasText: "chưa xác nhận thanh toán" }).waitFor();
  assert.equal(await code.count(), 1);
  await code.scrollIntoViewIfNeeded();
  await capture("invoice-qr");
  const amount = page.getByLabel("Số tiền chuyển (VND)").first();
  await amount.fill("150001");
  assert.equal(await code.count(), 0, "a changed amount removes the old code");
  assert.ok(await create.first().isDisabled());
  await amount.fill("100000");
  await act(clinic.owner.cookie, "billing/recordPaymentAction", { invoiceNo: invoice.invoiceNo, amount: 100000, method: "cash" });
  await create.first().click();
  await page.getByRole("alert").first().waitFor();
  assert.equal(await code.count(), 0, "no code for more than is still owed");
  await capture("balance-changed");

  await page.goto(`${baseUrl}/billing?patientId=${patient.id}`, { waitUntil: "networkidle" });
  await page.getByRole("button", { name: "EN", exact: true }).click();
  await page.getByRole("tab", { name: /^Invoices/ }).click();
  await page.getByRole("button", { name: "Bank transfer QR", exact: true }).first().click();
  await page.getByRole("button", { name: "Generate transfer QR", exact: true }).first().waitFor();
  await capture("english");
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "VI", exact: true }).click();

  // An answer that arrives after the person moved to another patient is not shown there.
  await openInvoice(patient.id);
  let release;
  await page.route("**/bank-transfer/qr", async (route) => { await new Promise((resolve) => { release = resolve; }); await route.continue().catch(() => {}); });
  const pending = page.waitForRequest("**/bank-transfer/qr");
  await create.first().click();
  await pending;
  await page.evaluate((id) => history.pushState(null, "", `/billing?patientId=${id}`), other.id);
  await page.getByText(other.fullName).first().waitFor();
  release();
  await page.waitForTimeout(500);
  assert.equal(await code.count(), 0, "a late code never appears under another patient");

  const payments = await prisma.payment.findMany({ where: { invoice: { organizationId: clinic.organizationId } } });
  assert.deepEqual(payments.map((payment) => Number(payment.amount)), [100000], "a code never records a payment");
  assert.deepEqual([errors, external], [[], []]);
  console.log("PASS bank transfer: account saved and hidden, code on this server, changed balance, late answer, vi/en, 1440/390/320");
} catch (error) {
  for (const page of browser.contexts().flatMap((context) => context.pages())) await page.screenshot({ path: `${out}/failure.png`, fullPage: true }).catch(() => {});
  throw error;
} finally {
  await browser.close();
  await prisma.$disconnect();
}
