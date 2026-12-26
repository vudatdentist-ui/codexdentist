import { runFormAction } from "../api";

/** What to tell the person when the server refuses a billing change, instead of "try again later". */
const refusals: ReadonlyArray<readonly [RegExp, string]> = [
  [/already has refund entries/, "billing-invoice-refund-void-unsupported"],
  [/paid source commission/, "billing-refund-paid-commission-unsupported"],
  [/different parameters/, "billing-refund-reference-conflict"],
  [/idempotency key is required/, "billing-refund-intent-missing"],
  [/^Commission .* with refund/, "billing-refund-commission-unreconciled"],
  [/^Refund ledger/, "billing-refund-ledger-unreconciled"],
  [/^Refund history/, "billing-refund-history-unreconciled"],
  [/cannot be adjusted/, "billing-invoice-adjustment-locked"],
  [/^(Invoice|Receipt)( \w+)? ledger/, "billing-invoice-ledger-unreconciled"],
  [/credit balance/, "billing-no-credit-balance"],
  [/^No invoiceable/, "billing-no-invoiceable-amount"],
  [/^No refundable/, "billing-bad-payment"],
  [/^Invalid date/, "billing-bad-date"],
  [/^Amount |amount must be positive/, "billing-money-invalid"],
];

function refusedAs(notFound: string) {
  return {
    errorNotice: "billing-database",
    statusNotices: { 403: "billing-denied", 404: notFound },
    messageNotices: refusals,
  };
}

export async function createInvoiceAction(formData: FormData) {
  await runFormAction("/actions/billing/createInvoiceAction", formData, {
    successNotice: "billing-created",
    ...refusedAs("billing-patient-not-found"),
  });
}

export async function recordPaymentAction(formData: FormData) {
  await runFormAction("/actions/billing/recordPaymentAction", formData, {
    successNotice: "billing-payment-recorded",
    ...refusedAs("billing-invoice-not-found"),
  });
}

export async function recordServiceReceiptAction(formData: FormData) {
  await runFormAction("/actions/billing/recordServiceReceiptAction", formData, {
    successNotice: "billing-service-receipt-recorded",
    ...refusedAs("billing-service-not-found"),
  });
}

export async function recordServiceReceiptAndInvoiceAction(formData: FormData) {
  await runFormAction("/actions/billing/recordServiceReceiptAndInvoiceAction", formData, {
    successNotice: "billing-service-receipt-invoiced",
    ...refusedAs("billing-service-not-found"),
  });
}

export async function recordPatientReceiptAction(formData: FormData) {
  await runFormAction("/actions/billing/recordPatientReceiptAction", formData, {
    successNotice: "billing-patient-receipt-recorded",
    ...refusedAs("billing-patient-not-found"),
  });
}

export async function issueServiceInvoiceAction(formData: FormData) {
  await runFormAction("/actions/billing/issueServiceInvoiceAction", formData, {
    successNotice: "billing-service-invoice-issued",
    ...refusedAs("billing-service-not-found"),
  });
}

export async function voidInvoiceAction(formData: FormData) {
  await runFormAction("/actions/billing/voidInvoiceAction", formData, {
    successNotice: "billing-voided",
    ...refusedAs("billing-invoice-not-found"),
  });
}

export async function adjustInvoiceAmountAction(formData: FormData) {
  await runFormAction("/actions/billing/adjustInvoiceAmountAction", formData, {
    successNotice: "billing-adjusted",
    ...refusedAs("billing-invoice-not-found"),
  });
}

export async function recordInvoiceRefundAction(formData: FormData) {
  await runFormAction("/actions/billing/recordInvoiceRefundAction", formData, {
    successNotice: "billing-refund-recorded",
    ...refusedAs("billing-invoice-not-found"),
  });
}

export async function createPaymentPlanReminderAction(formData: FormData) {
  await runFormAction("/actions/billing/createPaymentPlanReminderAction", formData, {
    successNotice: "billing-reminder-created",
    ...refusedAs("billing-patient-not-found"),
  });
}

export async function createPaymentPlanAction(formData: FormData) {
  await runFormAction("/actions/billing/createPaymentPlanAction", formData, {
    numberFields: ["installmentCount", "intervalDays"],
    successNotice: "billing-plan-created",
    ...refusedAs("billing-patient-not-found"),
  });
}
