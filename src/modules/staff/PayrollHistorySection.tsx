"use client";

import { FileText, WalletCards } from "lucide-react";
import Link from "next/link";
import { approvePayrollRunAction, markPayrollRunPaidAction, voidPayrollRunAction } from "@/app/(app)/staff/actions";
import { formatVnd } from "@/lib/data";
import { EmptyState, PanelHeader } from "@/shared/ui";
import { StatusPill, displayStatus, formatServiceInstanceCode, uiText } from "./staff-payroll-shared";
import type { StaffPayrollModel } from "./staff-payroll-model";

type Props = Pick<StaffPayrollModel, "accruals" | "activeStaffSection" | "canMutate" | "hrLabels" | "labels" | "language" | "payrollRuns">;

export function PayrollHistorySection({ accruals, activeStaffSection, canMutate, hrLabels, labels, language, payrollRuns }: Props) {
  return (
    <>
      {activeStaffSection === "payroll" ? (
        <>
      <section className="panel">
        <PanelHeader icon={WalletCards} title={labels.accruals} action={`${accruals.length}`} />
        <div className="payroll-accrual-list">
          {accruals.length > 0 ? (
            accruals.map((accrual) => (
              <article className="payroll-accrual-card" key={accrual.id}>
                <div>
                  <span className="code-chip">{formatServiceInstanceCode(accrual.serviceCode)}</span>
                  <strong>
                    {accrual.patientName} · {accrual.serviceName}
                  </strong>
                  <small>
                    {accrual.earnedProgressPercent}% · {accrual.ruleName ?? labels.defaultRule} ·{" "}
                    {accrual.createdAt}
                  </small>
                </div>
                <StatusPill status={accrual.status} />
                <strong>{formatVnd(accrual.totalAmount)}</strong>
                <div className="payroll-line-list">
                  {accrual.lines.map((line) => (
                    <span key={line.id}>
                      {line.userName} · {displayStatus(line.role, language)} ·{" "}
                      {formatVnd(line.amount)}
                    </span>
                  ))}
                </div>
              </article>
            ))
          ) : (
            <EmptyState label={labels.emptyAccruals} />
          )}
        </div>
      </section>

      <section className="panel">
        <PanelHeader icon={FileText} title={labels.payrollRuns} action={`${payrollRuns.length}`} />
        <div className="invoice-list">
          {payrollRuns.length > 0 ? (
            payrollRuns.map((run) => (
              <div className="invoice-row billing-invoice-row" key={run.id}>
                <div>
                  <strong>{run.periodStart} - {run.periodEnd}</strong>
                  <span>
                    {formatVnd(run.netAmount)} · {run.lineCount} lines ·{" "}
                    {run.clinicName ?? uiText[language].allClinics}
                  </span>
                  <small>
                    {labels.gross}: {formatVnd(run.grossAmount)} · {labels.deduction}:{" "}
                    {formatVnd(run.deductionAmount)}
                  </small>
                  <small>
                    {labels.generated} {run.generatedAt}
                    {run.approvedAt ? ` · ${labels.approvedAt} ${run.approvedAt}` : ""}
                    {run.paidAt ? ` · ${labels.paidAt} ${run.paidAt}` : ""}
                  </small>
                </div>
                <StatusPill status={run.status} />
                <div className="invoice-actions">
                  <Link href={`/staff/payroll-export?runId=${encodeURIComponent(run.id)}`}>
                    {hrLabels.exportPayroll}
                  </Link>
                  {run.status === "DRAFT" && (
                    <form
                      action={approvePayrollRunAction}
                      onSubmit={(event) => {
                        if (!window.confirm(labels.confirmApproveRun)) {
                          event.preventDefault();
                        }
                      }}
                    >
                      <input name="payrollRunId" type="hidden" value={run.id} />
                      <button type="submit" disabled={!canMutate}>
                        {labels.approve}
                      </button>
                    </form>
                  )}
                  {run.status === "APPROVED" && (
                    <form
                      action={markPayrollRunPaidAction}
                      onSubmit={(event) => {
                        if (!window.confirm(labels.confirmMarkPaid)) {
                          event.preventDefault();
                        }
                      }}
                    >
                      <input name="payrollRunId" type="hidden" value={run.id} />
                      <button type="submit" disabled={!canMutate}>
                        {labels.markPaid}
                      </button>
                    </form>
                  )}
                  {(run.status === "DRAFT" || run.status === "APPROVED") && (
                    <form
                      action={voidPayrollRunAction}
                      onSubmit={(event) => {
                        if (!window.confirm(labels.confirmVoidRun)) {
                          event.preventDefault();
                        }
                      }}
                    >
                      <input name="payrollRunId" type="hidden" value={run.id} />
                      <button type="submit" disabled={!canMutate}>
                        {labels.void}
                      </button>
                    </form>
                  )}
                </div>
              </div>
            ))
          ) : (
            <EmptyState label={labels.emptyRuns} />
          )}
        </div>
      </section>
        </>
      ) : null}
    </>
  );
}
