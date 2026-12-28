import { runFormAction } from "../api";

export async function createAccountingEntryAction(formData: FormData) {
  await runFormAction("/actions/accounting/createAccountingEntryAction", formData, {
    basePath: "/accounting",
    successNotice: "accounting-entry-created",
    errorNotice: "accounting-database",
    statusNotices: { 413: "accounting-attachment-large", 415: "accounting-attachment-type" },
  });
}

export async function voidAccountingEntryAction(formData: FormData) {
  await runFormAction("/actions/accounting/voidAccountingEntryAction", formData, {
    basePath: "/accounting",
    successNotice: "accounting-entry-voided",
    errorNotice: "accounting-database",
  });
}

export async function updateAccountingBudgetTargetAction(formData: FormData) {
  await runFormAction("/actions/accounting/updateAccountingBudgetTargetAction", formData, {
    basePath: "/accounting",
    successNotice: "accounting-budget-updated",
    errorNotice: "accounting-database",
  });
}
