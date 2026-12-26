"use client";

import { Activity, CalendarDays, FileText } from "lucide-react";
import { adjustAttendanceLogAction, clockInStaffAction, clockOutStaffAction, createLeaveRequestAction, createStaffShiftAction, updateLeaveRequestStatusAction } from "@/app/(app)/staff/actions";
import { Button, EmptyState, PanelHeader, RecordTile } from "@/shared/ui";
import { StatusPill, uiText, vietnamInputDateTime } from "./staff-payroll-shared";
import type { StaffPayrollModel } from "./staff-payroll-model";

type Props = Pick<StaffPayrollModel, "activeStaff" | "activeStaffSection" | "attendanceLogs" | "canMutate" | "formClinics" | "hrLabels" | "labels" | "language" | "leaveRequests" | "leaveTypeLabels" | "openAttendanceLogs" | "shifts" | "today">;

export function StaffTimeSection({ activeStaff, activeStaffSection, attendanceLogs, canMutate, formClinics, hrLabels, labels, language, leaveRequests, leaveTypeLabels, openAttendanceLogs, shifts, today }: Props) {
  return (
    <>
      {activeStaffSection === "time" || activeStaffSection === "leave" ? (
        <>
      <section className="content-grid service-management-grid">
        {activeStaffSection === "time" ? (
          <>
        <section className="panel">
          <PanelHeader icon={CalendarDays} title={hrLabels.shiftManagement} action={hrLabels.shift} />
          <details className="staff-workflow-details">
            <summary>{hrLabels.shiftWorkflow}</summary>
          <form action={createStaffShiftAction} className="staff-form">
            <label>
              {hrLabels.staffMember}
              <select name="staffProfileId" disabled={!canMutate || activeStaff.length === 0} required>
                {activeStaff.map((member) => (
                  <option value={member.id} key={member.id}>
                    {member.employeeCode} - {member.fullName}
                  </option>
                ))}
              </select>
            </label>
            <label>
              {uiText[language].clinicScope}
              <select name="clinicId" disabled={!canMutate} required>
                {formClinics.map((clinic) => (
                  <option value={clinic.id} key={clinic.id}>
                    {clinic.name}
                  </option>
                ))}
              </select>
            </label>
            <label>
              {hrLabels.date}
              <input name="date" type="date" defaultValue={today} disabled={!canMutate} required />
            </label>
            <label>
              {hrLabels.startTime}
              <input name="startTime" type="time" defaultValue="08:00" disabled={!canMutate} required />
            </label>
            <label>
              {hrLabels.endTime}
              <input name="endTime" type="time" defaultValue="17:00" disabled={!canMutate} required />
            </label>
            <label>
              {hrLabels.roleOnShift}
              <input name="roleOnShift" disabled={!canMutate} />
            </label>
            <label className="clinical-wide">
              {hrLabels.notes}
              <textarea name="notes" disabled={!canMutate} />
            </label>
            <Button
              variant="primary"
              type="submit"
              disabled={!canMutate || activeStaff.length === 0 || formClinics.length === 0}
            >
              <CalendarDays size={16} />
              {hrLabels.createShift}
            </Button>
          </form>
          </details>
        </section>
          </>
        ) : null}

        {activeStaffSection === "time" ? (
        <section className="panel">
          <PanelHeader icon={Activity} title={hrLabels.manualClockIn} action={`${openAttendanceLogs.length}`} />
          <details className="staff-workflow-details">
            <summary>{hrLabels.clockWorkflow}</summary>
          <form action={clockInStaffAction} className="staff-form">
            <label>
              {hrLabels.staffMember}
              <select name="staffProfileId" disabled={!canMutate || activeStaff.length === 0} required>
                {activeStaff.map((member) => (
                  <option value={member.id} key={member.id}>
                    {member.employeeCode} - {member.fullName}
                  </option>
                ))}
              </select>
            </label>
            <label>
              {uiText[language].clinicScope}
              <select name="clinicId" disabled={!canMutate} required>
                {formClinics.map((clinic) => (
                  <option value={clinic.id} key={clinic.id}>
                    {clinic.name}
                  </option>
                ))}
              </select>
            </label>
            <label className="clinical-wide">
              {hrLabels.notes}
              <textarea name="note" disabled={!canMutate} />
            </label>
            <Button
              variant="primary"
              type="submit"
              disabled={!canMutate || activeStaff.length === 0 || formClinics.length === 0}
            >
              <Activity size={16} />
              {hrLabels.clockIn}
            </Button>
          </form>
          </details>
        </section>
        ) : null}

        {activeStaffSection === "leave" ? (
        <section className="panel">
          <PanelHeader icon={FileText} title={hrLabels.leave} action={`${leaveRequests.length}`} />
          <details className="staff-workflow-details">
            <summary>{hrLabels.leaveWorkflow}</summary>
          <form action={createLeaveRequestAction} className="staff-form">
            <label>
              {hrLabels.staffMember}
              <select name="staffProfileId" disabled={!canMutate || activeStaff.length === 0} required>
                {activeStaff.map((member) => (
                  <option value={member.id} key={member.id}>
                    {member.employeeCode} - {member.fullName}
                  </option>
                ))}
              </select>
            </label>
            <label>
              {hrLabels.leaveType}
              <select name="leaveType" disabled={!canMutate} defaultValue="ANNUAL">
                {Object.entries(leaveTypeLabels).map(([value, label]) => (
                  <option value={value} key={value}>
                    {label}
                  </option>
                ))}
              </select>
            </label>
            <label>
              {labels.periodStart}
              <input name="startsAt" type="date" defaultValue={today} disabled={!canMutate} required />
            </label>
            <label>
              {labels.periodEnd}
              <input name="endsAt" type="date" defaultValue={today} disabled={!canMutate} required />
            </label>
            <label>
              {hrLabels.hours}
              <input name="hours" inputMode="decimal" disabled={!canMutate} />
            </label>
            <label className="clinical-wide">
              {hrLabels.reason}
              <textarea name="reason" disabled={!canMutate} />
            </label>
            <Button variant="primary" type="submit" disabled={!canMutate || activeStaff.length === 0}>
              <FileText size={16} />
              {hrLabels.submitLeave}
            </Button>
          </form>
          </details>
        </section>
        ) : null}
      </section>

      <section className="content-grid service-management-grid">
        {activeStaffSection === "time" ? (
          <>
        <section className="panel">
          <PanelHeader icon={CalendarDays} title={hrLabels.shift} action={`${shifts.length}`} />
          <div className="record-grid">
            {shifts.length > 0 ? (
              shifts.slice(0, 12).map((shift) => (
                <RecordTile
                  key={shift.id}
                  title={`${shift.staffName} · ${shift.roleOnShift ?? hrLabels.shift}`}
                  value={`${shift.startsAt} - ${shift.endsAt} · ${shift.clinicName}`}
                />
              ))
            ) : (
              <EmptyState label={hrLabels.emptyShifts} />
            )}
          </div>
        </section>
          </>
        ) : null}

        {activeStaffSection === "time" ? (
        <section className="panel">
          <PanelHeader icon={Activity} title={hrLabels.attendanceAdjustments} action={`${attendanceLogs.length}`} />
          <div className="invoice-list">
            {attendanceLogs.length > 0 ? (
              attendanceLogs.slice(0, 12).map((log) => {
                const clockIn = vietnamInputDateTime(log.clockInAtIso);
                const clockOut = vietnamInputDateTime(log.clockOutAtIso);

                return (
                  <div className="invoice-row billing-invoice-row staff-attendance-row" key={log.id}>
                    <div>
                      <strong>{log.staffName}</strong>
                      <span>
                        {log.clinicName} · {log.clockInAt}
                        {log.clockOutAt ? ` - ${log.clockOutAt}` : ` · ${hrLabels.openShift}`}
                      </span>
                      {log.note && <small>{log.note}</small>}
                    </div>
                    <StatusPill status={log.clockOutAt ? log.outStatus ?? "CLOSED" : "OPEN"} />
                    <div className="invoice-actions">
                      {!log.clockOutAt && (
                        <form action={clockOutStaffAction}>
                          <input name="attendanceLogId" type="hidden" value={log.id} />
                          <input name="outStatus" type="hidden" value="NORMAL" />
                          <button type="submit" disabled={!canMutate}>
                            {hrLabels.clockOut}
                          </button>
                        </form>
                      )}
                    </div>
                    <form
                      action={adjustAttendanceLogAction}
                      className="service-step-form staff-attendance-adjust-form"
                    >
                      <input name="attendanceLogId" type="hidden" value={log.id} />
                      <input name="clockInDate" type="date" defaultValue={clockIn.date} disabled={!canMutate} />
                      <input name="clockInTime" type="time" defaultValue={clockIn.time} disabled={!canMutate} />
                      <input name="clockOutDate" type="date" defaultValue={clockOut.date} disabled={!canMutate} />
                      <input name="clockOutTime" type="time" defaultValue={clockOut.time} disabled={!canMutate} />
                      <input name="outStatus" defaultValue={log.outStatus ?? "NORMAL"} disabled={!canMutate} />
                      <button type="submit" disabled={!canMutate}>
                        {hrLabels.adjustAttendance}
                      </button>
                    </form>
                  </div>
                );
              })
            ) : (
              <EmptyState label={hrLabels.emptyAttendance} />
            )}
          </div>
        </section>
        ) : null}

        {activeStaffSection === "leave" ? (
        <section className="panel">
          <PanelHeader icon={FileText} title={hrLabels.leave} action={`${leaveRequests.length}`} />
          <div className="invoice-list">
            {leaveRequests.length > 0 ? (
              leaveRequests.slice(0, 12).map((request) => (
                <div className="invoice-row billing-invoice-row" key={request.id}>
                  <div>
                    <strong>
                      {request.staffName} ·{" "}
                      {leaveTypeLabels[request.leaveType as keyof typeof leaveTypeLabels] ??
                        request.leaveType}
                    </strong>
                    <span>
                      {request.startsAt} - {request.endsAt} · {request.hours ?? 0}h
                    </span>
                    <small>{request.reason ?? "-"}</small>
                  </div>
                  <StatusPill status={request.status} />
                  {request.status === "REQUESTED" && (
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
                  )}
                </div>
              ))
            ) : (
              <EmptyState label={hrLabels.emptyLeave} />
            )}
          </div>
        </section>
        ) : null}
      </section>
        </>
      ) : null}
    </>
  );
}
