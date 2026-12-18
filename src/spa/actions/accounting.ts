import { runFormAction } from "../api";

export async function createAccountingEntryAction(formData: FormData) {
  await runFormAction("/actions/accounting/createAccountingEntryAction", formData, {
    basePath: "/accounting",
    successNotice: "accounting-entry-created",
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
