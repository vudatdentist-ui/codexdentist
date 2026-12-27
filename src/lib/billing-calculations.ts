import { serviceProgressIsCancelled, serviceProgressPercent } from "@/lib/service-presentation";

type StandaloneInvoice = { amount: number; paidAmount?: number; serviceId?: string; status: string };

/** Invoices of no treatment. Those of a treatment are counted through the treatment itself. */
function standaloneInvoiceTotals(invoices: StandaloneInvoice[]) {
  const counted = invoices.filter((invoice) => !invoice.serviceId && invoice.status !== "Void");
  return {
    charged: counted.reduce((sum, invoice) => sum + invoice.amount, 0),
    due: counted.filter((invoice) => isCollectableInvoiceStatus(invoice.status))
      .reduce((sum, invoice) => sum + invoiceBalanceAmount(invoice.amount, invoice.paidAmount), 0),
    paid: counted.reduce((sum, invoice) => sum + cappedPaidAmount(invoice.paidAmount, invoice.amount), 0),
  };
}

export function patientBillingTotals<T extends { finalPrice: number; progress: string }>(
  services: T[],
  appliedAmount: (service: T) => number,
  invoices: StandaloneInvoice[] = [],
) {
  const standalone = standaloneInvoiceTotals(invoices);
  const progressedServices = services.filter(
    (service) => serviceProgressPercent(service.progress) > 0 && !serviceProgressIsCancelled(service.progress),
  );
  const minimumDueAmount = progressedServices.reduce((sum, service) => sum + service.finalPrice, 0);
  const paidAmount = services.reduce(
    (sum, service) => sum + Math.min(appliedAmount(service), service.finalPrice),
    0,
  );
  return {
    progressedServices,
    minimumDueAmount: minimumDueAmount + standalone.charged,
    paidAmount: paidAmount + standalone.paid,
    dueAmount: Math.max(minimumDueAmount - paidAmount, 0) + standalone.due,
  };
}

export function cappedPaidAmount(paidAmount: number | null | undefined, amount: number) {
  return Math.min(Math.max(Number(paidAmount ?? 0) || 0, 0), Math.max(amount, 0));
}

export function invoiceBalanceAmount(amount: number, paidAmount: number | null | undefined) {
  return Math.max(Math.max(amount, 0) - cappedPaidAmount(paidAmount, amount), 0);
}

export function isCollectableInvoiceStatus(status: string) {
  return status !== "Paid" && status !== "Void";
}

export function serviceAppliedAmount(collectedAmount: number, creditAllocatedAmount: number) {
  return Math.max(collectedAmount, 0) + Math.max(creditAllocatedAmount, 0);
}

function serviceBillableCollectedAmount(finalPrice: number, appliedAmount: number) {
  return Math.min(Math.max(appliedAmount, 0), Math.max(finalPrice, 0));
}

export function serviceRemainingInvoiceCapacity(finalPrice: number, invoicedAmount: number) {
  return Math.max(Math.max(finalPrice, 0) - Math.max(invoicedAmount, 0), 0);
}

export function serviceUninvoicedAmount(
  finalPrice: number,
  appliedAmount: number,
  invoicedAmount: number,
) {
  return Math.max(
    serviceBillableCollectedAmount(finalPrice, appliedAmount) -
      Math.max(invoicedAmount, 0),
    0,
  );
}
