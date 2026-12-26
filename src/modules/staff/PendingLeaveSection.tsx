"use client";

import { FileText } from "lucide-react";
import { updateLeaveRequestStatusAction } from "@/app/(app)/staff/actions";
import { EmptyState, PanelHeader } from "@/shared/ui";
import { uiText } from "./staff-payroll-shared";
import type { StaffPayrollModel } from "./staff-payroll-model";

type Props = Pick<StaffPayrollModel, "activeStaffSection" | "canMutate" | "hrLabels" | "language" | "leaveTypeLabels" | "pendingLeaveRequests">;

export function PendingLeaveSection({ activeStaffSection, canMutate, hrLabels, language, leaveTypeLabels, pendingLeaveRequests }: Props) {
  return (
    <>
      {activeStaffSection === "leave" ? (
      <section className="panel">
        <PanelHeader
          icon={FileText}
          title={hrLabels.pendingLeave}
          action={`${pendingLeaveRequests.length}`}
        />
        <div className="settings-archive-note">{hrLabels.leavePolicyNote}</div>
        <div className="invoice-list">
          {pendingLeaveRequests.length > 0 ? (
            pendingLeaveRequests.slice(0, 8).map((request) => (
              <div className="invoice-row staff-pending-leave-row" key={request.id}>
                <div>
                  <strong>
                    {request.staffName} ·{" "}
                    {leaveTypeLabels[request.leaveType as keyof typeof leaveTypeLabels] ??
                      request.leaveType}
                  </strong>
                  <span>
                    {request.startsAt} - {request.endsAt} · {request.hours ?? 0}h
                  </span>
                  <small>
                    {request.clinicName ?? uiText[language].allClinics} ·{" "}
                    {request.reason ?? "-"}
                  </small>
                </div>
                <div className="invoice-actions">
                  <form action={updateLeaveRequestStatusAction}>
                    <input name="leaveRequestId" type="hidden" value={request.id} />
                    <input name="status" type="hidden" value="APPROVED" />
                    <button type="submit" disabled={!canMutate}>
                      {hrLabels.approveLeave}
                    </button>
                  </form>
                  <form action={updateLeaveRequestStatusAction}>
                    <input name="leaveRequestId" type="hidden" value={request.id} />
                    <input name="status" type="hidden" value="REJECTED" />
                    <button type="submit" disabled={!canMutate}>
                      {hrLabels.rejectLeave}
                    </button>
                  </form>
                </div>
              </div>
            ))
          ) : (
            <EmptyState label={hrLabels.noPendingLeave} />
          )}
        </div>
      </section>
      ) : null}
    </>
  );
}
