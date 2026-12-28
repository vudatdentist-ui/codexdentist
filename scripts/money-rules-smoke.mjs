// The money rules a clinic relies on, exercised through the production server: every
// test drives the public actions and then reads the ledger they left behind.
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { createRequire } from "node:module";
import { act, action, call, workspace } from "./api-client.mjs";
import { createTestClinic, openTestDatabase } from "./test-clinic.mjs";

const prisma = await openTestDatabase();
const { load } = createRequire(import.meta.url)("./source-loader.cjs");
const { patientBillingTotals, serviceAppliedAmount } = load("src/lib/billing-calculations.ts");
const { serviceProgressLabelFromPercent } = load("src/lib/service-presentation.ts");

const sum = (rows, field = "amount") => rows.reduce((total, row) => total + Math.round(Number(row[field]) * 100), 0) / 100;
const together = (count, run) => Promise.all(Array.from({ length: count }, (_, index) => run(index)));

try {
  const { suffix, organizationId, clinicId, owner, addPatient } = await createTestClinic(prisma, "money");
  const { cookie } = owner;
  const run = (name, body) => act(cookie, `billing/${name}Action`, body);
  const refused = async (name, body, why) => {
    const result = await action(cookie, `billing/${name}Action`, body);
    assert.ok(result.status >= 400 && result.status < 500, `${why}: got HTTP ${result.status} ${result.text}`);
  };
  let sequence = 0;
  const newPatient = () => addPatient({ leadSource: "FACEBOOK_ADS" });
  const newService = (patientId, finalPrice) => prisma.treatmentService.create({ data: { organizationId, clinicId, patientId, createdById: owner.id, serviceCode: `MR-${suffix}-${++sequence}`, serviceName: "Service", targetSummary: "R11", teeth: ["R11"], finalPrice, currentProgressPercent: 50, status: "IN_PROGRESS" } });
  const newInvoice = async (patientId, amount) => {
    await run("createInvoice", { patientId, amount, dueDate: "2033-01-01" });
    return prisma.invoice.findFirstOrThrow({ where: { patientId }, orderBy: { createdAt: "desc" } });
  };
  const ledger = async (invoiceId) => {
    const invoice = await prisma.invoice.findUniqueOrThrow({ where: { id: invoiceId }, include: { items: true, payments: true } });
    return { status: invoice.status, amount: Number(invoice.amount), paid: Number(invoice.paidAmount), items: sum(invoice.items), payments: invoice.payments.map((payment) => Number(payment.amount)).sort((a, b) => a - b) };
  };
  const credit = async (patientId) => Number((await prisma.patientCreditBalance.findUnique({ where: { patientId } }))?.amount ?? 0);

  // Voiding returns only what was collected, once.
  {
    const { id: patientId } = await newPatient();
    const invoice = await newInvoice(patientId, 100000);
    await run("recordPayment", { invoiceNo: invoice.invoiceNo, amount: 50000, method: "bank_transfer" });
    const attempts = await together(4, () => action(cookie, "billing/voidInvoiceAction", { invoiceNo: invoice.invoiceNo, reason: "Void" }));
    assert.ok(attempts.some((attempt) => attempt.status === 200), attempts[0].text);
    await action(cookie, "billing/voidInvoiceAction", { invoiceNo: invoice.invoiceNo, reason: "Again" });
    const after = await ledger(invoice.id);
    assert.deepEqual([after.status, after.paid, after.payments], ["VOID", 0, [-50000, 50000]]);
    assert.equal(await credit(patientId), 50000);
    await refused("recordPayment", { invoiceNo: invoice.invoiceNo, amount: 1000, method: "cash" }, "a void invoice takes no money");
    console.log("ok voiding releases the collected money exactly once");
  }

  // Refunds: one intent, one refund; never more than was paid; no void afterwards.
  {
    const { id: patientId } = await newPatient();
    const invoice = await newInvoice(patientId, 200000);
    await run("recordPayment", { invoiceNo: invoice.invoiceNo, amount: 200000, method: "cash" });
    const refund = (idempotencyKey, amount = 50000) => action(cookie, "billing/recordInvoiceRefundAction", { invoiceNo: invoice.invoiceNo, amount, method: "cash", idempotencyKey });
    const key = randomUUID();
    const replies = await together(5, () => refund(key));
    assert.ok(replies.some((reply) => reply.status < 300), replies[0].text);
    assert.deepEqual((await ledger(invoice.id)).payments, [-50000, 200000], "five clicks are one refund");
    assert.ok((await refund(key, 60000)).status >= 400, "the same intent cannot change its amount");
    assert.ok((await refund(randomUUID())).status < 300);
    assert.deepEqual([(await ledger(invoice.id)).paid, (await ledger(invoice.id)).payments], [100000, [-50000, -50000, 200000]]);
    await refund(randomUUID(), 100001);
    assert.deepEqual([(await ledger(invoice.id)).paid, sum((await ledger(invoice.id)).payments.map((amount) => ({ amount })))], [0, 0], "a refund stops at what is left");
    assert.ok((await refund(randomUUID(), 1)).status >= 400, "nothing is left to refund");
    assert.ok((await action(cookie, "billing/recordInvoiceRefundAction", { invoiceNo: invoice.invoiceNo, amount: 1000, method: "credit", idempotencyKey: randomUUID() })).status >= 400);
    await refused("voidInvoice", { invoiceNo: invoice.invoiceNo, reason: "Void" }, "refunded money cannot be released again");
    assert.equal(await credit(patientId), 0);
    console.log("ok refunds are counted once and stay within what was paid");
  }

  // Changing an amount is for an untouched single-line invoice only.
  {
    const { id: patientId } = await newPatient();
    const open = await newInvoice(patientId, 100000);
    await run("adjustInvoiceAmount", { invoiceNo: open.invoiceNo, amount: "123456.78", reason: "Adjust" });
    const adjusted = await ledger(open.id);
    assert.deepEqual([adjusted.amount, adjusted.items], [123456.78, 123456.78], "header and line move together");
    await run("recordPayment", { invoiceNo: open.invoiceNo, amount: 1000, method: "cash" });
    await refused("adjustInvoiceAmount", { invoiceNo: open.invoiceNo, amount: 90000, reason: "Adjust" }, "a paid invoice keeps its amount");
    await refused("recordPayment", { invoiceNo: open.invoiceNo, amount: 9999999, method: "bad\u0000" }, "an invalid method");
    const large = await newInvoice(patientId, "9876543210.55");
    await run("recordPayment", { invoiceNo: large.invoiceNo, amount: "9876543210.55", method: "cash" });
    assert.equal((await ledger(large.id)).status, "PAID", "large amounts keep every cent");
    console.log("ok amounts change only while nothing was collected, to the cent");
  }

  // Money collected for a treatment stays with it, whatever happens to its invoice.
  {
    const { id: patientId } = await newPatient();
    const service = await newService(patientId, 650000);
    await run("recordServiceReceipt", { treatmentServiceId: service.id, amount: 300000, method: "cash" });
    await run("issueServiceInvoice", { treatmentServiceId: service.id });
    const invoice = await prisma.invoice.findFirstOrThrow({ where: { patientId } });
    await run("voidInvoice", { invoiceNo: invoice.invoiceNo, reason: "Void" });
    assert.equal(await credit(patientId), 0, "service money is not turned into free credit");
    const kept = await prisma.receiptAllocation.findMany({ where: { treatmentServiceId: service.id } });
    assert.equal(sum(kept), 300000);
    await run("recordServiceReceipt", { treatmentServiceId: service.id, amount: 350001, method: "cash" });
    assert.equal(sum(await prisma.receiptAllocation.findMany({ where: { treatmentServiceId: service.id } })), 650000, "a treatment never takes more than its price");
    assert.equal(await credit(patientId), 1, "the surplus is the patient's credit");
    console.log("ok treatment money stays with the treatment");
  }

  // Referral commission follows the money that was kept.
  {
    await act(cookie, "settings/createSourceCommissionPolicyAction", { source: "FACEBOOK_ADS", name: `Policy ${suffix}`, ratePercent: 10 });
    const generate = () => action(cookie, "settings/generateSourceCommissionAccrualsAction", {});
    const { id: patientId } = await newPatient();
    const first = await newInvoice(patientId, 100000);
    await run("recordPayment", { invoiceNo: first.invoiceNo, amount: 100000, method: "cash" });
    await together(3, generate);
    const accruals = () => prisma.sourceCommissionAccrual.findMany({ where: { organizationId, patientId } });
    assert.deepEqual((await accruals()).map((row) => [Number(row.baseAmount), Number(row.commissionAmount)]), [[100000, 10000]], "simultaneous runs create one commission");
    const refund = (invoiceNo, amount) => action(cookie, "billing/recordInvoiceRefundAction", { invoiceNo, amount, method: "cash", idempotencyKey: randomUUID() });
    await Promise.all([refund(first.invoiceNo, 40000), generate(), generate()]);
    await generate();
    assert.equal((await ledger(first.id)).paid, 60000);
    assert.deepEqual((await accruals()).map((row) => [Number(row.baseAmount), Number(row.commissionAmount)]), [[60000, 6000]], "a refund lowers the commission");

    const { id: paidPatientId } = await newPatient();
    const settled = await newInvoice(paidPatientId, 100000);
    await run("recordPayment", { invoiceNo: settled.invoiceNo, amount: 100000, method: "cash" });
    await generate();
    const [accrual] = await prisma.sourceCommissionAccrual.findMany({ where: { organizationId, patientId: paidPatientId } });
    for (const status of ["APPROVED", "PAID"]) await act(cookie, "settings/updateSourceCommissionAccrualStatusAction", { accrualId: accrual.id, status });
    assert.ok((await refund(settled.invoiceNo, 10000)).status >= 400, "a paid commission blocks the refund instead of drifting");
    assert.deepEqual((await ledger(settled.id)).payments, [100000], "a refused refund leaves nothing behind");

    // 17.83% of 3,465,000 is 617,809.5: half a đồng rounds up, and a refund agrees with it. One
    // written by an older version, one đồng less, can still be refunded.
    await act(cookie, "settings/createSourceCommissionPolicyAction", { source: "GOOGLE_ADS", name: `Half ${suffix}`, ratePercent: 17.83 });
    for (const stored of [617810, 617809]) {
      const { id: halfPatientId } = await prisma.patient.update({ where: { id: (await newPatient()).id }, data: { leadSource: "GOOGLE_ADS" } });
      const half = await newInvoice(halfPatientId, 3465000);
      await run("recordPayment", { invoiceNo: half.invoiceNo, amount: 3465000, method: "cash" });
      await generate();
      const [made] = await prisma.sourceCommissionAccrual.findMany({ where: { organizationId, patientId: halfPatientId } });
      assert.equal(Number(made.commissionAmount), 617810, "half a đồng rounds up");
      await prisma.sourceCommissionAccrual.update({ where: { id: made.id }, data: { commissionAmount: stored } });
      assert.ok((await refund(half.invoiceNo, 1465000)).status < 300, `a commission of ${stored} does not block the refund`);
      assert.equal(Number((await prisma.sourceCommissionAccrual.findUniqueOrThrow({ where: { id: made.id } })).commissionAmount), 356600);
    }
    console.log("ok commission follows the money that was kept");
  }

  // Simultaneous work on one patient neither loses nor invents money.
  {
    const { id: patientId } = await newPatient();
    const results = await together(8, () => action(cookie, "billing/recordPatientReceiptAction", { patientId, amount: 10000, method: "cash" }));
    const accepted = results.filter((result) => result.status < 300).length;
    const receipts = await prisma.receipt.findMany({ where: { patientId } });
    assert.ok(accepted > 0 && receipts.length === accepted, "every accepted payment has one receipt");
    assert.equal(new Set(receipts.map((receipt) => receipt.receiptNo)).size, receipts.length);
    assert.equal(await credit(patientId), accepted * 10000);
    const invoice = await newInvoice(patientId, 100000);
    await together(4, () => action(cookie, "billing/recordPaymentAction", { invoiceNo: invoice.invoiceNo, amount: 60000, method: "cash" }));
    const after = await ledger(invoice.id);
    assert.ok(after.paid <= 100000 && sum(after.payments.map((amount) => ({ amount }))) === after.paid, "an invoice is never overpaid");
    console.log("ok simultaneous payments add up");
  }

  const read = async (path) => {
    const result = await call(path, { cookie });
    assert.equal(result.status, 200, result.text);
    return result.json;
  };

  // What a patient owes is one figure on every screen: treatments under way, plus invoices of no treatment.
  {
    const owed = async (patientId) => {
      const [patients, billing, services] = await Promise.all(["patients?includeAmountDue=true", `billing?patientId=${patientId}`, `services?patientId=${patientId}`].map((path) => read(`/api/v1/workspaces/${path}`)));
      const progress = (service) => ({ ...service, progress: serviceProgressLabelFromPercent(service.currentProgressPercent, service.status) });
      const figures = [
        patients.amountDueByPatient[patientId] ?? 0,
        patientBillingTotals(billing.treatmentServices.map(progress), (service) => serviceAppliedAmount(service.collectedAmount - service.refundedAmount, service.creditAllocatedAmount), billing.invoices).dueAmount,
        patientBillingTotals(services.treatmentServices.filter((service) => service.patientId === patientId).map(progress), (service) => serviceAppliedAmount(service.collectedAmount, service.creditAllocatedAmount), billing.invoices).dueAmount,
      ];
      assert.equal(new Set(figures).size, 1, `the patient list, billing and the record agree: ${figures}`);
      return figures[0];
    };
    const { id: patientId } = await newPatient();
    assert.equal(await owed(patientId), 0);
    const alone = await newInvoice(patientId, 270000);
    assert.equal(await owed(patientId), 270000, "an invoice of no treatment is owed");
    await run("recordPayment", { invoiceNo: alone.invoiceNo, amount: 70000, method: "cash" });
    assert.equal(await owed(patientId), 200000);
    const service = await newService(patientId, 650000);
    await run("recordServiceReceiptAndInvoice", { treatmentServiceId: service.id, amount: 300000, method: "cash" });
    assert.equal(await owed(patientId), 550000, "a treatment's own invoice is not counted twice");
    const invoice = await prisma.invoice.findFirstOrThrow({ where: { patientId, id: { not: alone.id } } });
    await run("voidInvoice", { invoiceNo: invoice.invoiceNo, reason: "Void" });
    assert.equal(await owed(patientId), 550000, "voiding an invoice gives no money back");
    await run("issueServiceInvoice", { treatmentServiceId: service.id });
    const again = await prisma.invoice.findFirstOrThrow({ where: { patientId, status: "PAID" } });
    await run("recordInvoiceRefund", { invoiceNo: again.invoiceNo, amount: 100000, method: "cash", idempotencyKey: randomUUID() });
    assert.equal(await owed(patientId), 650000, "money given back is owed again");
    await run("voidInvoice", { invoiceNo: (await newInvoice(patientId, 40000)).invoiceNo, reason: "Void" });
    assert.equal(await owed(patientId), 650000, "a void invoice is not owed");
    console.log("ok every screen shows the same amount due");
  }

  // Busy clinics: totals count every row, and one patient's money is never cut off by the others'.
  {
    const [{ id: patientId }, { id: crowd }] = [await newPatient(), await newPatient()];
    const receipt = (patient, index, amount, receivedAt) => ({ organizationId, clinicId, patientId: patient, receiptNo: `MR-R-${suffix}-${index}`, amount, allocatedAmount: 0, unallocatedAmount: amount, method: "cash", receivedAt: new Date(receivedAt) });
    await prisma.receipt.createMany({ data: [receipt(patientId, "old", 123000, "2020-01-05T03:00:00Z"), ...Array.from({ length: 640 }, (_, index) => receipt(crowd, index, 1000, "2031-05-10T03:00:00Z"))] });
    await prisma.accountingCategory.create({ data: { organizationId, code: "COLLECTIONS", name: "Collections", kind: "INCOME" } });
    const rent = await prisma.accountingCategory.create({ data: { organizationId, code: "FACILITY", name: "Rent", kind: "EXPENSE" } });
    await prisma.accountingEntry.createMany({ data: Array.from({ length: 450 }, () => ({ organizationId, clinicId, categoryId: rent.id, kind: "EXPENSE", amount: 100, occurredAt: new Date("2031-05-11T03:00:00Z"), description: "Rules", sourceType: "manual" })) });
    const books = await read("/api/v1/workspaces/accounting?periodMonth=2031-05");
    assert.deepEqual([books.summary.collections, books.summary.totalExpenses, books.summary.operatingProfit], [640000, 45000, 595000], "a month's books hold every receipt and expense");
    assert.equal(books.entries.length, 1090);
    const mine = await read(`/api/v1/workspaces/billing?patientId=${patientId}`);
    assert.deepEqual(mine.receipts.map((row) => row.amount), [123000], "an old receipt is still on the patient's account");
    const invoiceOfCrowd = await prisma.invoice.create({ data: { organizationId, clinicId, patientId: crowd, invoiceNo: `MR-P-${suffix}`, status: "PAID", amount: 450, paidAmount: 450, dueDate: new Date("2033-01-01") } });
    await prisma.payment.createMany({ data: Array.from({ length: 450 }, (_, index) => ({ invoiceId: invoiceOfCrowd.id, amount: 1, method: "cash", paidAt: new Date(Date.UTC(2032, 0, 1, 0, index)) })) });
    const theirs = await read(`/api/v1/workspaces/billing?patientId=${crowd}`);
    assert.equal(theirs.statementLines.filter((line) => line.kind === "PAYMENT").length, 450);
    assert.equal(theirs.receipts.filter((row) => row.id.startsWith("legacy-payment-")).length, 450);
    console.log("ok long ledgers are counted to the last row");
  }

  // The dashboard and the reports tell the same story, on Vietnamese days.
  {
    const { id: patientId } = await newPatient();
    const production = (value) => (value.clinicReports ?? value.clinicSummaries).reduce((total, clinic) => total + clinic.production, 0);
    await prisma.invoice.createMany({ data: [
      ["2031-02-28T16:59:59.999Z", 7000], // the last moment of February in Vietnam
      ["2031-01-31T17:00:00.000Z", 5000], // the first moment of February in Vietnam
      ["2031-02-28T17:00:00.000Z", 90000], // already March
      ["2031-01-31T16:59:59.999Z", 80000], // still January
    ].map(([createdAt, amount], index) => ({ organizationId, clinicId, patientId, invoiceNo: `MR-${suffix}-${index}`, status: "OPEN", amount, paidAmount: 0, dueDate: new Date("2033-01-01"), createdAt: new Date(createdAt) })) });
    const february = await read("/api/v1/workspaces/reports?from=2031-02-01&to=2031-02-28");
    assert.equal(production(february), 12000, "a month holds exactly its own days");
    const today = new Intl.DateTimeFormat("en-CA", { timeZone: "Asia/Ho_Chi_Minh" }).format(new Date());
    const reports = await read(`/api/v1/workspaces/reports?from=${today.slice(0, 8)}01&to=${today}`);
    const dashboard = await read("/api/v1/workspaces/dashboard");
    assert.ok(production(reports) > 0);
    assert.equal(production(dashboard), production(reports), "dashboard and reports agree on this month");
    console.log("ok dashboard and reports agree, on Vietnamese days");
  }

  const drift = await prisma.$queryRaw`SELECT i."invoiceNo" FROM "Invoice" i LEFT JOIN "Payment" p ON p."invoiceId" = i.id
    WHERE i."organizationId" = ${organizationId} GROUP BY i.id HAVING COALESCE(SUM(p.amount), 0) <> i."paidAmount"`;
  assert.deepEqual(drift, [], "every invoice equals its payments");

  // Money given back is owed again, can be collected again, and is gone from every total.
  {
    const books = await createTestClinic(prisma, "books");
    const post = (name, body) => act(books.owner.cookie, `billing/${name}Action`, body);
    const { id: patientId } = await books.addPatient();
    const service = await prisma.treatmentService.create({ data: { organizationId: books.organizationId, clinicId: books.clinicId, patientId, createdById: books.owner.id, serviceCode: `RF-${books.suffix}`, serviceName: "Service", targetSummary: "R11", teeth: ["R11"], finalPrice: 1000000, currentProgressPercent: 100, status: "COMPLETED" } });
    const collect = (amount, over) => post("recordServiceReceipt", { treatmentServiceId: service.id, amount, method: "cash", ...over });
    const { invoiceNo } = (await post("recordServiceReceiptAndInvoice", { treatmentServiceId: service.id, amount: 1000000, method: "cash" }));
    const refund = (amount) => post("recordInvoiceRefund", { invoiceNo, amount, method: "cash", idempotencyKey: randomUUID() });
    const owed = async () => (await workspace(books.owner.cookie, `patients?includeAmountDue=true`)).json.amountDueByPatient[patientId] ?? 0;
    const paid = async () => Number((await prisma.invoice.findUniqueOrThrow({ where: { organizationId_invoiceNo: { organizationId: books.organizationId, invoiceNo } } })).paidAmount);
    await refund(400000);
    assert.deepEqual([await owed(), await paid()], [400000, 600000]);
    await collect(300000);
    assert.deepEqual([await owed(), await paid()], [100000, 900000], "new money for the treatment settles its invoice");
    await post("recordPayment", { invoiceNo, amount: 100000, method: "cash" });
    assert.deepEqual([await owed(), await paid()], [0, 1000000], "so does paying the invoice");
    assert.equal(await prisma.patientCreditBalance.count({ where: { patientId, amount: { gt: 0 } } }), 0);

    // The same save sent again, at once and later.
    const requestKey = randomUUID();
    const advance = (over) => action(books.owner.cookie, "billing/recordPatientReceiptAction", { patientId, amount: 50000, method: "cash", requestKey, ...over });
    const replies = await together(4, () => advance());
    assert.equal(new Set(replies.map((reply) => reply.json?.receiptNo)).size, 1, JSON.stringify(replies.map((reply) => reply.text)));
    assert.equal((await advance({ amount: 60000 })).status, 409, "a key belongs to one amount");
    assert.equal(await prisma.receipt.count({ where: { patientId, requestKey } }), 1);
    for (const method of ["transfer", "credit_balance"]) assert.equal((await advance({ method, requestKey: randomUUID() })).status, 400, `${method} is not a way to receive money`);

    const day = new Date(Date.now() + 7 * 3600e3).toISOString().slice(0, 10);
    const month = day.slice(0, 7);
    const run = (name, body) => act(books.owner.cookie, `accounting/${name}Action`, body);
    const accounts = async () => (await workspace(books.owner.cookie, `accounting?periodMonth=${month}`)).json;
    await action(books.owner.cookie, "accounting/createAccountingEntryAction", { categoryId: "none", kind: "EXPENSE", amount: 1, occurredAt: day, description: "x" });
    await prisma.accountingCategory.createMany({ data: [["COLLECTIONS", "INCOME"], ["OTHER_EXPENSE", "EXPENSE"]].map(([code, kind]) => ({ organizationId: books.organizationId, code, kind, name: code, nameEn: code })), skipDuplicates: true });
    const kept = 1000000 - 400000 + 300000 + 100000 + 50000;
    assert.equal((await accounts()).summary.collections, kept, "accounting");
    const report = (await workspace(books.owner.cookie, `reports?from=${day}&to=${day}`)).json;
    assert.deepEqual([report.summary.collection, report.summary.operatingProfit], [kept, kept], "reports");
    const today = (await workspace(books.owner.cookie, "dashboard")).text;
    assert.ok(today.includes(new Intl.NumberFormat("vi-VN").format(kept)), "dashboard");

    // A mistaken entry leaves the totals and stays on record.
    const category = await prisma.accountingCategory.findFirstOrThrow({ where: { organizationId: books.organizationId, code: "OTHER_EXPENSE" } });
    const entry = (await run("createAccountingEntry", { clinicId: books.clinicId, categoryId: category.id, kind: "EXPENSE", amount: 700000, occurredAt: day, description: "Typed wrong" })).id;
    assert.equal((await accounts()).summary.totalExpenses, 700000);
    assert.equal((await action(cookie, "accounting/voidAccountingEntryAction", { entryId: entry, reason: "Not mine" })).status, 404, "another tenant's entry");
    await run("voidAccountingEntry", { entryId: entry, reason: "Sai số tiền" });
    assert.equal((await accounts()).summary.totalExpenses, 0);
    const struck = await prisma.accountingEntry.findUniqueOrThrow({ where: { id: entry } });
    assert.deepEqual([struck.voidReason, struck.voidedById, Number(struck.amount)], ["Sai số tiền", books.owner.id, 700000]);
    console.log("ok refunds leave every total and can be collected again");
  }

  console.log("ok money rules");
} finally {
  await prisma.$disconnect();
}
