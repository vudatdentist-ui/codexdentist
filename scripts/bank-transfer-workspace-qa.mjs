// Bank transfer in the real app: the owner adds accounts in Settings, then an amount and an
// account are enough for a code. Nothing leaves the clinic's own server.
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
  const bin = page.getByLabel(/^Ngân hàng/);
  const account = page.getByLabel("Số tài khoản", { exact: true });
  const save = page.getByRole("button", { name: "Thêm tài khoản", exact: true });
  await bin.waitFor();
  assert.equal(await account.inputValue(), "");
  assert.equal(await save.isDisabled(), true, "an account must be confirmed first");
  await bin.scrollIntoViewIfNeeded();
  await capture("settings-empty");
  const add = async (bank, number, listed) => {
    await bin.selectOption({ label: bank });
    await account.fill(number);
    await page.getByLabel("Chủ tài khoản", { exact: true }).fill("SYNTHETIC TEST ONLY");
    await page.getByRole("checkbox", { name: /Tôi đã đối chiếu/ }).check();
    await save.click();
    await page.getByRole("list", { name: "Tài khoản đã thêm" }).getByText(listed).waitFor();
    assert.equal(await account.inputValue(), "", "a saved account is not shown again");
  };
  await add("Vietcombank", "0000 0000 0011", "Vietcombank · …0011");
  await add("KienlongBank", "000000000022", "KienlongBank · …0022");
  await add("ACB", "000000000033", "ACB · …0033");
  page.once("dialog", (dialog) => dialog.accept());
  await page.getByRole("button", { name: "Xóa ACB …0033", exact: true }).click();
  await page.getByText("ACB · …0033").waitFor({ state: "detached" });
  await capture("settings-accounts");

  const openInvoice = async (patientId) => {
    await page.goto(`${baseUrl}/billing?patientId=${patientId}`, { waitUntil: "networkidle" });
    await page.getByRole("tab", { name: /^Hóa đơn/ }).click();
    await page.getByRole("button", { name: "QR chuyển khoản", exact: true }).first().click();
  };
  const code = page.locator('img[src^="data:image/png;base64,"]');
  const amount = page.getByLabel("Số tiền chuyển (VND)");
  const choice = page.getByLabel("Tài khoản nhận tiền");
  const details = page.getByRole("group", { name: "Mã QR chuyển khoản" });
  await openInvoice(patient.id);
  await code.waitFor();
  assert.match(await details.innerText(), /150\.000 ₫[\s\S]*TT INV\d+/, "the balance and a message are filled in");
  const first = await code.getAttribute("src");
  await capture("invoice-qr");
  await choice.selectOption({ label: "KienlongBank · …0022" });
  await details.getByText("000000000022").waitFor();
  assert.notEqual(await code.getAttribute("src"), first, "another account is another code");
  await amount.fill("150001");
  assert.equal(await code.count(), 0, "a changed amount removes the old code");
  await page.getByRole("alert").filter({ hasText: "chỉ còn" }).waitFor();
  await act(clinic.owner.cookie, "billing/recordPaymentAction", { invoiceNo: invoice.invoiceNo, amount: 100000, method: "cash" });
  await amount.fill("100000");
  await page.getByRole("alert").filter({ hasText: "Chưa tạo được mã" }).waitFor();
  assert.equal(await code.count(), 0, "no code for more than is still owed");
  await capture("balance-changed");

  // Taking money without an invoice: the code appears beside the receipt form.
  await page.goto(`${baseUrl}/billing?patientId=${patient.id}`, { waitUntil: "networkidle" });
  const receipt = page.locator("form.billing-balance-form");
  await receipt.locator('select[name="method"]').selectOption("bank_transfer");
  await receipt.locator('input[inputmode="decimal"]').fill("2500000");
  await code.waitFor();
  assert.match(await details.innerText(), /2\.500\.000 ₫[\s\S]*TT PT\d{6}/);
  await capture("receipt-qr");
  await receipt.locator('select[name="method"]').selectOption("cash");
  assert.equal(await code.count(), 0);

  await page.goto(`${baseUrl}/billing?patientId=${patient.id}`, { waitUntil: "networkidle" });
  await page.locator(".workspace-account > summary").click();
  await page.getByRole("button", { name: "EN", exact: true }).click();
  await page.getByRole("tab", { name: /^Invoices/ }).click();
  await page.getByRole("button", { name: "Bank transfer QR", exact: true }).first().click();
  await page.getByText("Account holder").waitFor();
  await capture("english");
  await page.keyboard.press("Escape");
  if (!await page.locator(".language-switch").isVisible()) await page.locator(".workspace-account > summary").click();
  await page.getByRole("button", { name: "VI", exact: true }).click();

  // An answer that arrives after the person moved to another patient is not shown there.
  let release;
  await page.route("**/bank-transfer/qr", async (route) => { await new Promise((resolve) => { release = resolve; }); await route.continue().catch(() => {}); });
  const pending = page.waitForRequest("**/bank-transfer/qr");
  await openInvoice(patient.id);
  await pending;
  await page.evaluate((id) => history.pushState(null, "", `/billing?patientId=${id}`), other.id);
  await page.getByText(other.fullName).first().waitFor();
  release();
  await page.waitForTimeout(500);
  assert.equal(await code.count(), 0, "a late code never appears under another patient");

  const payments = await prisma.payment.findMany({ where: { invoice: { organizationId: clinic.organizationId } } });
  assert.deepEqual(payments.map((payment) => Number(payment.amount)), [100000], "a code never records a payment");
  assert.deepEqual([errors, external], [[], []]);
  console.log("PASS bank transfer: accounts added and removed, code for an invoice and an advance, changed amount, account and balance, late answer, vi/en, 1440/390/320");
} catch (error) {
  for (const page of browser.contexts().flatMap((context) => context.pages())) await page.screenshot({ path: `${out}/failure.png`, fullPage: true }).catch(() => {});
  throw error;
} finally {
  await browser.close();
  await prisma.$disconnect();
}
