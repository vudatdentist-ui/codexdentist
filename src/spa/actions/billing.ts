import { runFormAction } from "../api";

export async function createInvoiceAction(formData: FormData) {
  await runFormAction("/actions/billing/createInvoiceAction", formData, {
    basePath: "/billing",
    successNotice: "billing-invoice-created",
    errorNotice: "billing-database",
  });
}

export async function recordPaymentAction(formData: FormData) {
  await runFormAction("/actions/billing/recordPaymentAction", formData, {
    basePath: "/billing",
    successNotice: "billing-payment-recorded",
    errorNotice: "billing-database",
  });
}

export async function recordServiceReceiptAction(formData: FormData) {
  await runFormAction("/actions/billing/recordServiceReceiptAction", formData, {
    basePath: "/billing",
    successNotice: "billing-receipt-recorded",
    errorNotice: "billing-database",
  });
}

export async function recordServiceReceiptAndInvoiceAction(formData: FormData) {
  await runFormAction("/actions/billing/recordServiceReceiptAndInvoiceAction", formData, {
    basePath: "/billing",
    successNotice: "billing-receipt-invoiced",
    errorNotice: "billing-database",
  });
}

export async function recordPatientReceiptAction(formData: FormData) {
  await runFormAction("/actions/billing/recordPatientReceiptAction", formData, {
    basePath: "/billing",
    successNotice: "billing-receipt-recorded",
    errorNotice: "billing-database",
  });
}

export async function issueServiceInvoiceAction(formData: FormData) {
  await runFormAction("/actions/billing/issueServiceInvoiceAction", formData, {
    basePath: "/billing",
    successNotice: "billing-invoice-created",
    errorNotice: "billing-database",
  });
}

export async function voidInvoiceAction(formData: FormData) {
  await runFormAction("/actions/billing/voidInvoiceAction", formData, {
    basePath: "/billing",
    successNotice: "billing-invoice-voided",
    errorNotice: "billing-database",
  });
}

export async function adjustInvoiceAmountAction(formData: FormData) {
  await runFormAction("/actions/billing/adjustInvoiceAmountAction", formData, {
    basePath: "/billing",
    successNotice: "billing-invoice-adjusted",
    errorNotice: "billing-database",
  });
}

export async function recordInvoiceRefundAction(formData: FormData) {
  await runFormAction("/actions/billing/recordInvoiceRefundAction", formData, {
    basePath: "/billing",
    successNotice: "billing-refund-recorded",
    errorNotice: "billing-database",
  });
}

export async function createPaymentPlanReminderAction(formData: FormData) {
  await runFormAction("/actions/billing/createPaymentPlanReminderAction", formData, {
    basePath: "/billing",
    successNotice: "billing-reminder-created",
    errorNotice: "billing-database",
  });
}

export async function createPaymentPlanAction(formData: FormData) {
  await runFormAction("/actions/billing/createPaymentPlanAction", formData, {
    numberFields: ["installmentCount", "intervalDays"],
    basePath: "/billing",
    successNotice: "billing-plan-created",
    errorNotice: "billing-database",
  });
}
