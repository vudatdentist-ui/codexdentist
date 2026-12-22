import { runFormAction } from "../api";

export async function createInvoiceAction(formData: FormData) {
  await runFormAction("/actions/billing/createInvoiceAction", formData, {
    successNotice: "billing-created",
    errorNotice: "billing-database",
  });
}

export async function recordPaymentAction(formData: FormData) {
  await runFormAction("/actions/billing/recordPaymentAction", formData, {
    successNotice: "billing-payment-recorded",
    errorNotice: "billing-database",
  });
}

export async function recordServiceReceiptAction(formData: FormData) {
  await runFormAction("/actions/billing/recordServiceReceiptAction", formData, {
    successNotice: "billing-service-receipt-recorded",
    errorNotice: "billing-database",
  });
}

export async function recordServiceReceiptAndInvoiceAction(formData: FormData) {
  await runFormAction("/actions/billing/recordServiceReceiptAndInvoiceAction", formData, {
    successNotice: "billing-service-receipt-invoiced",
    errorNotice: "billing-database",
  });
}

export async function recordPatientReceiptAction(formData: FormData) {
  await runFormAction("/actions/billing/recordPatientReceiptAction", formData, {
    successNotice: "billing-patient-receipt-recorded",
    errorNotice: "billing-database",
  });
}

export async function issueServiceInvoiceAction(formData: FormData) {
  await runFormAction("/actions/billing/issueServiceInvoiceAction", formData, {
    successNotice: "billing-service-invoice-issued",
    errorNotice: "billing-database",
  });
}

export async function voidInvoiceAction(formData: FormData) {
  await runFormAction("/actions/billing/voidInvoiceAction", formData, {
    successNotice: "billing-voided",
    errorNotice: "billing-database",
  });
}

export async function adjustInvoiceAmountAction(formData: FormData) {
  await runFormAction("/actions/billing/adjustInvoiceAmountAction", formData, {
    successNotice: "billing-adjusted",
    errorNotice: "billing-database",
  });
}

export async function recordInvoiceRefundAction(formData: FormData) {
  await runFormAction("/actions/billing/recordInvoiceRefundAction", formData, {
    successNotice: "billing-refund-recorded",
    errorNotice: "billing-database",
  });
}

export async function createPaymentPlanReminderAction(formData: FormData) {
  await runFormAction("/actions/billing/createPaymentPlanReminderAction", formData, {
    successNotice: "billing-reminder-created",
    errorNotice: "billing-database",
  });
}

export async function createPaymentPlanAction(formData: FormData) {
  await runFormAction("/actions/billing/createPaymentPlanAction", formData, {
    numberFields: ["installmentCount", "intervalDays"],
    successNotice: "billing-plan-created",
    errorNotice: "billing-database",
  });
}
