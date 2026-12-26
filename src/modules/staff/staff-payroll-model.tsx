"use client";

import { useSearchParams } from "next/navigation";
import { useMemo, useState, type MouseEvent } from "react";
import type { DayButtonProps } from "react-day-picker";
import { useAppLanguage } from "@/components/AppLanguage";
import { visibleActionNoticeParam } from "@/lib/action-notices";
import type { Clinic } from "@/lib/data";
import type { StaffPayrollWorkspace } from "@/lib/payroll-types";
import type { SettingsWorkspace } from "@/lib/settings-types";
import { dateKeyToNoonDate, isDateKeyInRange, staffCalendarMonthTag, startOfCalendarMonth, useNoticeText, vietnamDateKey, vietnamTodayDate } from "./staff-payroll-shared";
import { getLabels, getHrLabels, getLeaveTypeLabels } from "./staff-payroll-labels";

export function useStaffPayrollModel({
  settingsWorkspace,
  staffPayrollWorkspace,
  visibleClinics,
}: {
  settingsWorkspace?: SettingsWorkspace | null;
  staffPayrollWorkspace?: StaffPayrollWorkspace | null;
  visibleClinics: Clinic[];
}) {
  const { language } = useAppLanguage();
  const searchParams = useSearchParams();
  const notice = useNoticeText(visibleActionNoticeParam(searchParams.get("notice")));
  const [activeStaffSection, setActiveStaffSection] = useState<
    "overview" | "time" | "leave" | "payroll"
  >("overview");
  const labels = getLabels(language);
  const rawStaff = staffPayrollWorkspace?.staff ?? [];
  const rawAccruals = staffPayrollWorkspace?.accruals ?? [];
  const rawPayrollRuns = staffPayrollWorkspace?.payrollRuns ?? [];
  const rawPayrollPolicies = staffPayrollWorkspace?.payrollPolicies ?? [];
  const rawShifts = staffPayrollWorkspace?.shifts ?? [];
  const rawAttendanceLogs = staffPayrollWorkspace?.attendanceLogs ?? [];
  const rawLeaveRequests = staffPayrollWorkspace?.leaveRequests ?? [];
  const canMutate = staffPayrollWorkspace?.canMutate ?? false;
  const canManageAllClinics = staffPayrollWorkspace?.canManageAllClinics ?? false;
  const [staffClinicFilter, setStaffClinicFilter] = useState("all");
  const visibleStaffClinicIds = useMemo(
    () => new Set(visibleClinics.map((clinic) => clinic.id)),
    [visibleClinics],
  );
  const scopedStaff = rawStaff.filter(
    (member) => member.clinicId === null || visibleStaffClinicIds.has(member.clinicId),
  );
  const scopedStaffUserIds = new Set(scopedStaff.map((member) => member.userId));
  const scopedAccruals = rawAccruals.filter(
    (accrual) =>
      visibleStaffClinicIds.has(accrual.clinicId) ||
      accrual.lines.some((line) => scopedStaffUserIds.has(line.userId)),
  );
  const scopedPayrollRuns = rawPayrollRuns.filter(
    (run) => run.clinicId === null || visibleStaffClinicIds.has(run.clinicId),
  );
  const scopedShifts = rawShifts.filter((shift) => visibleStaffClinicIds.has(shift.clinicId));
  const scopedAttendanceLogs = rawAttendanceLogs.filter((log) =>
    visibleStaffClinicIds.has(log.clinicId),
  );
  const scopedLeaveRequests = rawLeaveRequests.filter(
    (request) => request.clinicId === null || visibleStaffClinicIds.has(request.clinicId),
  );
  const clinicMatchesFilter = (clinicId: string | null) =>
    staffClinicFilter === "all" || clinicId === null || clinicId === staffClinicFilter;
  const staff = scopedStaff.filter((member) => clinicMatchesFilter(member.clinicId));
  const accruals = scopedAccruals;
  const payrollRuns = scopedPayrollRuns.filter((run) => clinicMatchesFilter(run.clinicId));
  const payrollPolicies = rawPayrollPolicies.filter(
    (policy) => policy.clinicId === null || visibleStaffClinicIds.has(policy.clinicId),
  );
  const shifts = scopedShifts.filter((shift) => clinicMatchesFilter(shift.clinicId));
  const attendanceLogs = scopedAttendanceLogs.filter((log) => clinicMatchesFilter(log.clinicId));
  const leaveRequests = scopedLeaveRequests.filter((request) =>
    clinicMatchesFilter(request.clinicId),
  );
  const formClinics =
    staffClinicFilter === "all"
      ? visibleClinics
      : visibleClinics.filter((clinic) => clinic.id === staffClinicFilter);
  // Organization-wide payroll is only available to roles that manage every clinic.
  const payrollScope =
    staffClinicFilter === "all" && !canManageAllClinics
      ? visibleClinics[0]?.id ?? "all"
      : staffClinicFilter;
  const selectedPayrollPolicy =
    payrollPolicies.find((policy) => policy.scopeKey === payrollScope) ??
    payrollPolicies.find((policy) => policy.scopeKey === "all") ??
    null;
  const payrollPolicyDefaults = {
    includeBaseSalary: selectedPayrollPolicy?.includeBaseSalary ?? true,
    standardWorkdays: String(selectedPayrollPolicy?.standardWorkdays ?? 26),
    taxPercent: String(selectedPayrollPolicy?.taxPercent ?? 0),
    insurancePercent: String(selectedPayrollPolicy?.insurancePercent ?? 0),
    otherDeductionAmount: String(selectedPayrollPolicy?.otherDeductionAmount ?? 0),
    roleOverridesJson: selectedPayrollPolicy?.roleOverridesJson ?? "",
    staffOverridesJson: selectedPayrollPolicy?.staffOverridesJson ?? "",
  };
  const activeStaff = staff.filter((member) => member.active);
  const openAttendanceLogs = attendanceLogs.filter((log) => !log.clockOutAt);
  const earnedAccruals = accruals.filter((accrual) => accrual.status === "EARNED");
  const totalAccrual = earnedAccruals.reduce(
    (total, accrual) => total + accrual.totalAmount,
    0,
  );
  const today = vietnamTodayDate();
  const monthStart = `${today.slice(0, 8)}01`;
  const [selectedStaffCalendarDate, setSelectedStaffCalendarDate] = useState(today);
  const [staffDayModalDate, setStaffDayModalDate] = useState<string | null>(null);
  const [staffCalendarMonth, setStaffCalendarMonth] = useState(() =>
    startOfCalendarMonth(today),
  );
  const hrLabels = getHrLabels(language);
  const leaveTypeLabels = getLeaveTypeLabels(language);
  const todayAttendanceRows = attendanceLogs.filter(
    (log) => vietnamDateKey(log.clockInAtIso) === today,
  );
  const presentStaffIds = new Set(todayAttendanceRows.map((log) => log.staffProfileId));
  const approvedLeaveToday = leaveRequests.filter((request) => {
    if (request.status !== "APPROVED") {
      return false;
    }

    return isDateKeyInRange(today, {
      startKey: vietnamDateKey(request.startsAtIso),
      endKey: vietnamDateKey(request.endsAtIso),
    });
  });
  const pendingLeaveToday = leaveRequests.filter((request) => {
    if (request.status !== "REQUESTED") {
      return false;
    }

    return isDateKeyInRange(today, {
      startKey: vietnamDateKey(request.startsAtIso),
      endKey: vietnamDateKey(request.endsAtIso),
    });
  });
  const onLeaveStaffIds = new Set(
    approvedLeaveToday
      .map((request) => request.staffProfileId)
      .filter((staffProfileId) => !presentStaffIds.has(staffProfileId)),
  );
  const pendingLeaveStaffIds = new Set(
    pendingLeaveToday
      .map((request) => request.staffProfileId)
      .filter(
        (staffProfileId) =>
          !presentStaffIds.has(staffProfileId) && !onLeaveStaffIds.has(staffProfileId),
      ),
  );
  const scheduledFutureShiftByStaff = new Map(
    shifts
      .filter((shift) => {
        if (shift.status === "CANCELLED" || vietnamDateKey(shift.startsAtIso) !== today) {
          return false;
        }

        return (
          new Date(shift.startsAtIso).getTime() > Date.now() &&
          !presentStaffIds.has(shift.staffProfileId) &&
          !onLeaveStaffIds.has(shift.staffProfileId) &&
          !pendingLeaveStaffIds.has(shift.staffProfileId)
        );
      })
      .sort((left, right) => left.startsAtIso.localeCompare(right.startsAtIso))
      .map((shift) => [shift.staffProfileId, shift]),
  );
  const scheduledFutureStaffIds = new Set(scheduledFutureShiftByStaff.keys());
  const todayTrackedStaffIds = new Set(activeStaff.map((member) => member.id));
  const absentStaffIds = Array.from(todayTrackedStaffIds).filter(
    (staffProfileId) =>
      !presentStaffIds.has(staffProfileId) &&
      !onLeaveStaffIds.has(staffProfileId) &&
      !pendingLeaveStaffIds.has(staffProfileId) &&
      !scheduledFutureStaffIds.has(staffProfileId),
  );
  const staffById = new Map(activeStaff.map((member) => [member.id, member]));
  const presentTodayStaff = Array.from(presentStaffIds)
    .map((staffProfileId) => staffById.get(staffProfileId))
    .filter((member): member is (typeof activeStaff)[number] => Boolean(member));
  const onLeaveTodayStaff = Array.from(onLeaveStaffIds)
    .map((staffProfileId) => staffById.get(staffProfileId))
    .filter((member): member is (typeof activeStaff)[number] => Boolean(member));
  const pendingLeaveTodayStaff = Array.from(pendingLeaveStaffIds)
    .map((staffProfileId) => staffById.get(staffProfileId))
    .filter((member): member is (typeof activeStaff)[number] => Boolean(member));
  const absentTodayStaff = absentStaffIds
    .map((staffProfileId) => staffById.get(staffProfileId))
    .filter((member): member is (typeof activeStaff)[number] => Boolean(member));
  const pendingLeaveRequests = leaveRequests
    .filter((request) => request.status === "REQUESTED")
    .sort((left, right) => left.startsAtIso.localeCompare(right.startsAtIso));
  const leaveRequestMatchesDate = (
    request: (typeof leaveRequests)[number],
    dateKey: string,
  ) =>
    isDateKeyInRange(dateKey, {
      startKey: vietnamDateKey(request.startsAtIso),
      endKey: vietnamDateKey(request.endsAtIso),
    });
  const leaveRequestsForDate = (
    dateKey: string,
    status: (typeof leaveRequests)[number]["status"],
  ) =>
    leaveRequests
      .filter((request) => request.status === status && leaveRequestMatchesDate(request, dateKey))
      .sort((left, right) => left.staffName.localeCompare(right.staffName));
  const staffListItemFromMember = (member: (typeof activeStaff)[number]) => ({
    clinicName: member.clinicName,
    employeeCode: member.employeeCode,
    fullName: member.fullName,
    id: member.id,
  });
  const scheduledFutureTodayStaff = Array.from(scheduledFutureShiftByStaff.entries())
    .map(([staffProfileId, shift]) => {
      const member = staffById.get(staffProfileId);

      if (!member) {
        return null;
      }

      return {
        ...staffListItemFromMember(member),
        employeeCode: shift.roleOnShift
          ? `${shift.roleOnShift} · ${shift.startsAt} - ${shift.endsAt}`
          : `${shift.startsAt} - ${shift.endsAt}`,
      };
    })
    .filter((member): member is ReturnType<typeof staffListItemFromMember> => Boolean(member));
  const getExpectedWorkingStaffForDate = (
    dateKey: string,
    approvedLeave: Array<(typeof leaveRequests)[number]>,
    pendingLeave: Array<(typeof leaveRequests)[number]>,
  ) => {
    const blockedStaffIds = new Set([
      ...approvedLeave.map((request) => request.staffProfileId),
      ...pendingLeave.map((request) => request.staffProfileId),
    ]);
    const shiftByStaff = new Map(
      shifts
        .filter(
          (shift) =>
            shift.status !== "CANCELLED" &&
            vietnamDateKey(shift.startsAtIso) === dateKey,
        )
        .sort((left, right) => left.startsAtIso.localeCompare(right.startsAtIso))
        .map((shift) => [shift.staffProfileId, shift]),
    );

    return activeStaff
      .filter((member) => !blockedStaffIds.has(member.id))
      .map((member) => {
        const shift = shiftByStaff.get(member.id);

        return {
          clinicName: shift?.clinicName ?? member.clinicName,
          employeeCode: shift
            ? shift.roleOnShift
              ? `${shift.roleOnShift} · ${shift.startsAt} - ${shift.endsAt}`
              : `${shift.startsAt} - ${shift.endsAt}`
            : member.employeeCode,
          fullName: member.fullName,
          id: member.id,
        };
      })
      .sort((left, right) => left.fullName.localeCompare(right.fullName));
  };
  const getStaffCalendarDay = (dateKey: string) => {
    const approvedLeave = leaveRequestsForDate(dateKey, "APPROVED");
    const pendingLeave = leaveRequestsForDate(dateKey, "REQUESTED");

    return {
      approvedLeave,
      dateKey,
      pendingLeave,
      working: getExpectedWorkingStaffForDate(dateKey, approvedLeave, pendingLeave),
    };
  };
  const selectedStaffDay = getStaffCalendarDay(selectedStaffCalendarDate);
  const staffDayModalDay = staffDayModalDate
    ? getStaffCalendarDay(staffDayModalDate)
    : null;
  const staffCalendarSelectedDate = dateKeyToNoonDate(selectedStaffDay.dateKey);
  const StaffCalendarDayButton = (props: DayButtonProps) => {
    const dateKey = vietnamDateKey(props.day.date);
    const daySummary = getStaffCalendarDay(dateKey);
    const isMonthStart = props.day.date.getDate() === 1;
    const handleClick = (event: MouseEvent<HTMLButtonElement>) => {
      if (props.disabled) {
        return;
      }

      setSelectedStaffCalendarDate(dateKey);
      setStaffDayModalDate(dateKey);
      props.onClick?.(event);
    };

    return (
      <button
        {...props}
        className={`${props.className ?? ""} staff-day-picker-button${
          isMonthStart ? " month-start" : ""
        }`}
        type="button"
        disabled={props.disabled}
        onClick={handleClick}
      >
        <span className="staff-day-picker-topline">
          <span className="staff-day-picker-date">{props.day.date.getDate()}</span>
          {isMonthStart ? (
            <span className="staff-month-start-badge">
              {staffCalendarMonthTag(props.day.date, language)}
            </span>
          ) : null}
        </span>
        <span className="staff-day-picker-stats">
          {([
            ["work", daySummary.working.length, hrLabels.calendarWorkShort],
            ["leave", daySummary.approvedLeave.length, hrLabels.calendarLeaveShort],
            ["pending", daySummary.pendingLeave.length, hrLabels.calendarPendingShort],
          ] as const).map(([kind, count, label]) => count > 0 ? <span className={kind} key={kind} title={`${label}: ${count}`}>{count}<span className="visually-hidden"> {label}</span></span> : null)}
        </span>
      </button>
    );
  };

  return { StaffCalendarDayButton, absentTodayStaff, accruals, activeStaff, activeStaffSection, attendanceLogs, canManageAllClinics, canMutate, earnedAccruals, formClinics, hrLabels, labels, language, leaveRequests, leaveTypeLabels, monthStart, notice, onLeaveTodayStaff, openAttendanceLogs, payrollPolicyDefaults, payrollRuns, payrollScope, pendingLeaveRequests, pendingLeaveTodayStaff, presentTodayStaff, scheduledFutureTodayStaff, selectedPayrollPolicy, selectedStaffDay, setActiveStaffSection, setSelectedStaffCalendarDate, setStaffCalendarMonth, setStaffClinicFilter, setStaffDayModalDate, settingsWorkspace, shifts, staffCalendarMonth, staffCalendarSelectedDate, staffClinicFilter, staffDayModalDay, staffPayrollWorkspace, today, totalAccrual, visibleClinics };
}

export type StaffPayrollModel = ReturnType<typeof useStaffPayrollModel>;
