"use client";

import { X } from "lucide-react";
import Link from "next/link";
import { useEffect, useRef, useState } from "react";
import { cancelAppointmentAction, rescheduleAppointmentAction, updateAppointmentStatusAction } from "@/app/(app)/schedule/actions";
import { useAppLanguage, type Language } from "@/components/AppLanguage";
import type { Appointment } from "@/lib/data";
import type { ScheduleWorkspace } from "@/lib/schedule-types";
import { Button, IconButton, OperationalDialog, StatusPill as BaseStatusPill } from "@/shared/ui";
import { currentVietnamDateInput, vietnamDateInputFromIso, vietnamTimeInputFromIso } from "./schedule-dates";
import { displayStatus, statusClass, type scheduleText } from "./schedule-text";

export type ScheduleFilterContext = {
  clinicId: string;
  date: string;
  dateTo: string;
  providerFilter: string;
  statusFilter: string;
};

export function ScheduleFilterHiddenFields({ context }: { context: ScheduleFilterContext }) {
  return (
    <>
      <input name="clinicId" type="hidden" value={context.clinicId} />
      <input name="date" type="hidden" value={context.date} />
      <input name="dateTo" type="hidden" value={context.dateTo} />
      <input name="providerFilter" type="hidden" value={context.providerFilter} />
      <input name="statusFilter" type="hidden" value={context.statusFilter} />
    </>
  );
}

function StatusPill({ status }: { status: string }) {
  const { language } = useAppLanguage();
  return <BaseStatusPill label={displayStatus(status, language)} status={status} />;
}

export function ScheduleAppointmentRow({
  appointment,
  chairs,
  canMutate,
  labels,
  language,
  scheduleContext,
  text,
}: {
  appointment: Appointment;
  chairs: ScheduleWorkspace["chairs"];
  canMutate: boolean;
  labels: Record<string, string>;
  language: Language;
  scheduleContext: ScheduleFilterContext;
  text: (typeof scheduleText)[Language];
}) {
  const isLate =
    appointment.startsAt &&
    Date.parse(appointment.startsAt) < Date.now() &&
    !["Arrived", "In chair", "Completed", "Cancelled", "No-show"].includes(
      appointment.status,
    );
  const appointmentDate = appointment.startsAt
    ? vietnamDateInputFromIso(appointment.startsAt)
    : scheduleContext.date;
  const isPastAppointmentDay = appointmentDate < currentVietnamDateInput();
  const assignedChair = chairs.find((chair) => chair.id === appointment.chairId);
  const canChangeAppointment = canMutate && !isPastAppointmentDay;
  const pastLockedLabel =
    language === "vi" ? "Đã qua ngày hẹn" : "Past appointment";

  return (
    <div className={`schedule-row ${statusClass(appointment.status)}`}>
      <div>
        <strong>{appointment.time}</strong>
        <span>{appointment.duration}m</span>
        {isLate ? <small className="appointment-warning">{labels.late}</small> : null}
        {isPastAppointmentDay ? (
          <small className="appointment-locked">{pastLockedLabel}</small>
        ) : null}
      </div>
      <div>
        <strong>{appointment.patient}</strong>
        <span>{appointment.procedure}</span>
      </div>
      <div>
        <strong>{appointment.provider}</strong>
        <span>{text.provider}</span>
      </div>
      <div>
        <strong>{appointment.room}</strong>
        <span>{assignedChair ? assignedChair.operationalStatus === "BUSY" ? labels.busy : labels.ready : labels.selectChair}</span>
      </div>
      <div>
        {canChangeAppointment ? (
          <AppointmentStatusSelect
            appointment={appointment}
            chairs={chairs}
            labels={labels}
            language={language}
            scheduleContext={scheduleContext}
          />
        ) : (
          <StatusPill status={appointment.status} />
        )}
      </div>
      <div className="appointment-actions schedule-row-actions">
        <div className="appointment-quick-links">
          <Link href={`/journey?patientId=${encodeURIComponent(appointment.patientId)}`}>
            {labels.openChart}
          </Link>
          <Link href={`/billing?patientId=${encodeURIComponent(appointment.patientId)}`}>
            {labels.openBilling}
          </Link>
        </div>
        {!canChangeAppointment && canMutate ? (
          <span className="appointment-action-note">{pastLockedLabel}</span>
        ) : null}
        {canChangeAppointment && appointment.startsAt && appointment.endsAt && ["Requested", "Confirmed"].includes(appointment.status) ? (
          <RescheduleAppointmentButton
            appointment={appointment}
            label={text.reschedule}
            title={text.rescheduleTitle}
            saveLabel={text.save}
            language={language}
            scheduleContext={scheduleContext}
          />
        ) : null}
      </div>
    </div>
  );
}

function RescheduleAppointmentButton({
  appointment,
  label,
  title,
  saveLabel,
  language,
  scheduleContext,
}: {
  appointment: Appointment;
  label: string;
  title: string;
  saveLabel: string;
  language: Language;
  scheduleContext: ScheduleFilterContext;
}) {
  const [open, setOpen] = useState(false);
  if (!appointment.startsAt) return null;
  const date = vietnamDateInputFromIso(appointment.startsAt);
  const time = vietnamTimeInputFromIso(appointment.startsAt);
  return (
    <>
      <Button onClick={() => setOpen(true)}>
        {label}
      </Button>
      {open ? (
        <OperationalDialog label={title} onClose={() => setOpen(false)}>
          <form
            action={rescheduleAppointmentAction}
            className="progress-modal appointment-reschedule-modal"
            onClick={(event) => event.stopPropagation()}
            onSubmit={() => setOpen(false)}
          >
            <div className="progress-modal-header">
              <div>
                <span>{appointment.patient}</span>
                <h3>{title}</h3>
              </div>
              <IconButton
                small
                onClick={() => setOpen(false)}
                label={language === "vi" ? "Đóng" : "Close"}
              >
                <X size={16} />
              </IconButton>
            </div>
            <input name="appointmentId" type="hidden" value={appointment.id} />
            <input type="hidden" name="patientId" value={appointment.patientId} />
            <input type="hidden" name="expectedStartsAt" value={appointment.startsAt} />
            <input type="hidden" name="expectedEndsAt" value={appointment.endsAt} />
            <div className="booking-form modal-form-grid">
              <label>
                {language === "vi" ? "Ngày mới" : "New date"}
                <input name="date" type="date" min={currentVietnamDateInput()} defaultValue={date} required />
              </label>
              <label>
                {language === "vi" ? "Giờ mới" : "New time"}
                <input name="startTime" type="time" defaultValue={time} required />
              </label>
              <label>
                {language === "vi" ? "Thời lượng (phút)" : "Duration (minutes)"}
                <input name="duration" type="number" min="15" max="240" step="1" defaultValue={appointment.duration} required />
              </label>
            </div>
            <input type="hidden" name="clinicId" value={appointment.clinicId} />
            <input type="hidden" name="providerFilter" value={scheduleContext.providerFilter} />
            <div className="progress-modal-actions">
              <Button onClick={() => setOpen(false)}>
                {language === "vi" ? "Hủy" : "Cancel"}
              </Button>
              <Button variant="primary" type="submit">{saveLabel}</Button>
            </div>
          </form>
        </OperationalDialog>
      ) : null}
    </>
  );
}

const appointmentStatusOptions = [
  { value: "REQUESTED", status: "Requested" },
  { value: "CONFIRMED", status: "Confirmed" },
  { value: "ARRIVED", status: "Arrived" },
  { value: "IN_CHAIR", status: "In chair" },
  { value: "COMPLETED", status: "Completed" },
  { value: "NO_SHOW", status: "No-show" },
  { value: "CANCELLED", status: "Cancelled" },
] as const;

type AppointmentStatusValue = (typeof appointmentStatusOptions)[number]["value"];

function appointmentStatusValue(status: Appointment["status"]) {
  return appointmentStatusOptions.find((option) => option.status === status)?.value ?? "CONFIRMED";
}

function AppointmentStatusSelect({
  appointment,
  chairs,
  labels,
  language,
  scheduleContext,
}: {
  appointment: Appointment;
  chairs: ScheduleWorkspace["chairs"];
  labels: Record<string, string>;
  language: Language;
  scheduleContext: ScheduleFilterContext;
}) {
  const currentStatus = appointmentStatusValue(appointment.status);
  const [selectedStatus, setSelectedStatus] = useState(currentStatus);
  const [chairModalOpen, setChairModalOpen] = useState(false);
  const statusFormRef = useRef<HTMLFormElement>(null);
  const cancelFormRef = useRef<HTMLFormElement>(null);
  const modalChairs = chairs.filter(
    (chair) =>
      chair.clinicId === appointment.clinicId &&
      (chair.operationalStatus !== "BUSY" || chair.id === appointment.chairId),
  );

  useEffect(() => {
    setSelectedStatus(currentStatus);
  }, [currentStatus]);

  function submitStatus(status: AppointmentStatusValue) {
    setSelectedStatus(status);
    window.setTimeout(() => statusFormRef.current?.requestSubmit(), 0);
  }

  function handleStatusChange(value: AppointmentStatusValue) {
    if (value === currentStatus) return;

    if (value === "IN_CHAIR") {
      setSelectedStatus(value);
      setChairModalOpen(true);
      return;
    }

    if (value === "NO_SHOW" && !window.confirm(labels.confirmNoShow)) {
      setSelectedStatus(currentStatus);
      return;
    }

    if (value === "CANCELLED") {
      if (!window.confirm(labels.confirmCancel)) {
        setSelectedStatus(currentStatus);
        return;
      }
      setSelectedStatus(value);
      window.setTimeout(() => cancelFormRef.current?.requestSubmit(), 0);
      return;
    }

    submitStatus(value);
  }

  return (
    <div className="appointment-status-control">
      <form ref={statusFormRef} action={updateAppointmentStatusAction} hidden>
        <input name="appointmentId" type="hidden" value={appointment.id} />
        <input name="patientId" type="hidden" value={appointment.patientId} />
        <input name="status" type="hidden" value={selectedStatus} />
        <ScheduleFilterHiddenFields context={scheduleContext} />
      </form>
      <form ref={cancelFormRef} action={cancelAppointmentAction} hidden>
        <input name="appointmentId" type="hidden" value={appointment.id} />
        <input name="patientId" type="hidden" value={appointment.patientId} />
        <ScheduleFilterHiddenFields context={scheduleContext} />
      </form>
      <select
        aria-label={labels.status}
        value={selectedStatus}
        onChange={(event) => handleStatusChange(event.target.value as AppointmentStatusValue)}
      >
        {appointmentStatusOptions.map((option) => (
          <option value={option.value} key={option.value}>
            {displayStatus(option.status, language)}
          </option>
        ))}
      </select>
      {chairModalOpen ? (
        <OperationalDialog label={labels.selectChair} onClose={() => {
            setChairModalOpen(false);
            setSelectedStatus(currentStatus);
          }}>
          <form
            action={updateAppointmentStatusAction}
            className="progress-modal appointment-chair-modal"
            onClick={(event) => event.stopPropagation()}
          >
            <div className="progress-modal-header">
              <div>
                <span>{appointment.patient}</span>
                <h3>{labels.selectChair}</h3>
              </div>
              <IconButton
                small
                onClick={() => {
                  setChairModalOpen(false);
                  setSelectedStatus(currentStatus);
                }}
                label={language === "vi" ? "Đóng" : "Close"}
              >
                <X size={16} />
              </IconButton>
            </div>
            <input name="appointmentId" type="hidden" value={appointment.id} />
            <input name="patientId" type="hidden" value={appointment.patientId} />
            <input name="status" type="hidden" value="IN_CHAIR" />
            <ScheduleFilterHiddenFields context={scheduleContext} />
            <div className="appointment-chair-grid">
              {modalChairs.length > 0 ? (
                modalChairs.map((chair) => (
                  <Button name="chairId" type="submit" value={chair.id} key={chair.id}>
                    {chair.name}
                  </Button>
                ))
              ) : (
                <span className="appointment-action-note">{labels.selectChair}</span>
              )}
            </div>
          </form>
        </OperationalDialog>
      ) : null}
    </div>
  );
}
