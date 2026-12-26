"use client";

import { Activity, CalendarDays, X } from "lucide-react";
import { DayPicker } from "react-day-picker";
import { enUS, vi } from "react-day-picker/locale";
import { IconButton, MetricCard, OperationalDialog, PanelHeader } from "@/shared/ui";
import { StaffTodayList, staffCalendarDayLabel, vietnamDateKey } from "./staff-payroll-shared";
import type { StaffPayrollModel } from "./staff-payroll-model";

type Props = Pick<StaffPayrollModel, "StaffCalendarDayButton" | "absentTodayStaff" | "activeStaffSection" | "hrLabels" | "language" | "leaveTypeLabels" | "onLeaveTodayStaff" | "pendingLeaveTodayStaff" | "presentTodayStaff" | "scheduledFutureTodayStaff" | "selectedStaffDay" | "setSelectedStaffCalendarDate" | "setStaffCalendarMonth" | "setStaffDayModalDate" | "staffCalendarMonth" | "staffCalendarSelectedDate" | "staffDayModalDay" | "today">;

export function StaffOverviewSection({ StaffCalendarDayButton, absentTodayStaff, activeStaffSection, hrLabels, language, leaveTypeLabels, onLeaveTodayStaff, pendingLeaveTodayStaff, presentTodayStaff, scheduledFutureTodayStaff, selectedStaffDay, setSelectedStaffCalendarDate, setStaffCalendarMonth, setStaffDayModalDate, staffCalendarMonth, staffCalendarSelectedDate, staffDayModalDay, today }: Props) {
  return (
    <>
      {activeStaffSection === "overview" ? (
        <>
      <section className="panel">
        <PanelHeader icon={Activity} title={hrLabels.todayDashboard} action={staffCalendarDayLabel(today, language)} />
        <div className="metric-grid staff-ops-metric-grid">
          <MetricCard
            label={hrLabels.scheduledToday}
            value={String(scheduledFutureTodayStaff.length)}
            tone="blue"
          />
          <MetricCard
            label={hrLabels.presentToday}
            value={String(presentTodayStaff.length)}
            tone="green"
          />
          <MetricCard
            label={hrLabels.onLeaveToday}
            value={String(onLeaveTodayStaff.length)}
            tone="amber"
          />
          <MetricCard
            label={hrLabels.pendingLeave}
            value={String(pendingLeaveTodayStaff.length)}
            tone="violet"
          />
          <MetricCard
            label={hrLabels.absentToday}
            value={String(absentTodayStaff.length)}
            tone="rose"
          />
        </div>
        <div className="staff-roster-grid">
          {([
            [hrLabels.presentToday, presentTodayStaff, "present"],
            [hrLabels.scheduledToday, scheduledFutureTodayStaff, "future"],
            [hrLabels.onLeaveToday, onLeaveTodayStaff, "leave"],
            [hrLabels.pendingLeave, pendingLeaveTodayStaff, "pending"],
            [hrLabels.absentToday, absentTodayStaff, "absent"],
          ] as const).map(([title, items, tone]) => items.length > 0 ? <StaffTodayList emptyLabel="-" items={items} key={tone} title={title} tone={tone} /> : null)}
        </div>
      </section>

      <section className="panel staff-calendar-panel">
        <PanelHeader
          icon={CalendarDays}
          title={hrLabels.calendar30}
          action={staffCalendarDayLabel(selectedStaffDay?.dateKey ?? today, language)}
        />
        <p className="staff-calendar-hint">{hrLabels.calendarHint}</p>
        <p className="staff-calendar-legend" aria-hidden="true">
          <span className="work">{hrLabels.calendarWorkShort}</span>
          <span className="leave">{hrLabels.calendarLeaveShort}</span>
          <span className="pending">{hrLabels.calendarPendingShort}</span>
        </p>
        <DayPicker
          className="staff-day-picker"
          components={{ DayButton: StaffCalendarDayButton }}
          fixedWeeks
          locale={language === "vi" ? vi : enUS}
          mode="single"
          month={staffCalendarMonth}
          onMonthChange={setStaffCalendarMonth}
          onSelect={(date) => {
            if (!date) {
              return;
            }

            const dateKey = vietnamDateKey(date);

            setSelectedStaffCalendarDate(dateKey);
            setStaffDayModalDate(dateKey);
          }}
          selected={staffCalendarSelectedDate}
          showOutsideDays
          weekStartsOn={1}
        />
      </section>

      {staffDayModalDay ? (
        <OperationalDialog label={hrLabels.selectedDayModalTitle} onClose={() => setStaffDayModalDate(null)}>
          <div
            className="progress-modal staff-day-modal"

            onMouseDown={(event) => event.stopPropagation()}
          >
            <div className="progress-modal-header">
              <div>
                <span>{hrLabels.selectedDayModalTitle}</span>
                <h3>{staffCalendarDayLabel(staffDayModalDay.dateKey, language)}</h3>
              </div>
              <IconButton
                onClick={() => setStaffDayModalDate(null)}
                label={hrLabels.close}
              >
                <X size={18} />
              </IconButton>
            </div>
            <div className="staff-day-modal-grid">
              <StaffTodayList
                title={`${hrLabels.scheduledWork} (${staffDayModalDay.working.length})`}
                items={staffDayModalDay.working}
                emptyLabel={hrLabels.noSelectedDayWork}
                limit={null}
                tone="present"
              />
              <StaffTodayList
                title={`${hrLabels.leave} (${staffDayModalDay.approvedLeave.length})`}
                items={staffDayModalDay.approvedLeave.map((request) => ({
                  id: request.id,
                  employeeCode:
                    leaveTypeLabels[request.leaveType as keyof typeof leaveTypeLabels] ??
                    request.leaveType,
                  fullName: request.staffName,
                  clinicName: `${request.startsAt} - ${request.endsAt}`,
                }))}
                emptyLabel={hrLabels.noSelectedDayLeave}
                limit={null}
                tone="leave"
              />
              <StaffTodayList
                title={`${hrLabels.pendingLeave} (${staffDayModalDay.pendingLeave.length})`}
                items={staffDayModalDay.pendingLeave.map((request) => ({
                  id: request.id,
                  employeeCode:
                    leaveTypeLabels[request.leaveType as keyof typeof leaveTypeLabels] ??
                    request.leaveType,
                  fullName: request.staffName,
                  clinicName: `${request.startsAt} - ${request.endsAt}`,
                }))}
                emptyLabel={hrLabels.noSelectedDayPending}
                limit={null}
                tone="pending"
              />
            </div>
          </div>
        </OperationalDialog>
      ) : null}
        </>
      ) : null}
    </>
  );
}
