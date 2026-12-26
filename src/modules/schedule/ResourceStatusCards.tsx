"use client";

import { updateChairOperationalStatusAction, updateProviderOperationalStatusAction } from "@/app/(app)/schedule/actions";
import type { Appointment } from "@/lib/data";
import type { ScheduleWorkspace } from "@/lib/schedule-types";
import { ScheduleFilterHiddenFields, type ScheduleFilterContext } from "./AppointmentControls";

export function ChairStatusCard({
  chair,
  appointment,
  canMutate,
  labels,
  scheduleContext,
}: {
  chair: ScheduleWorkspace["chairs"][number];
  appointment?: Appointment;
  canMutate: boolean;
  labels: Record<string, string>;
  scheduleContext: ScheduleFilterContext;
}) {
  const isBusy = Boolean(appointment) || chair.operationalStatus === "BUSY";

  return (
    <article className={`chair-status-card ${isBusy ? "busy" : "ready"}`}>
      <div>
        <strong>{chair.name}</strong>
        <span>{isBusy ? labels.busy : labels.ready}</span>
      </div>
      {appointment ? (
        <small>{appointment.patient} · {appointment.provider}</small>
      ) : null}
      {canMutate ? (
        <div className="status-toggle-actions">
          <ChairOperationalStatusForm
            appointment={appointment}
            chair={chair}
            label={labels.busyAction}
            patientId={appointment?.patientId}
            scheduleContext={scheduleContext}
            status="BUSY"
          />
          <ChairOperationalStatusForm
            appointment={appointment}
            chair={chair}
            label={appointment ? labels.chairReady : labels.readyAction}
            patientId={appointment?.patientId}
            scheduleContext={scheduleContext}
            status="READY"
          />
        </div>
      ) : null}
    </article>
  );
}

function ChairOperationalStatusForm({
  appointment,
  chair,
  label,
  patientId,
  scheduleContext,
  status,
}: {
  appointment?: Appointment;
  chair: ScheduleWorkspace["chairs"][number];
  label: string;
  patientId?: string;
  scheduleContext: ScheduleFilterContext;
  status: "READY" | "BUSY";
}) {
  return (
    <form action={updateChairOperationalStatusAction}>
      <input name="chairId" type="hidden" value={chair.id} />
      <input name="appointmentId" type="hidden" value={appointment?.id ?? ""} />
      <input name="patientId" type="hidden" value={patientId ?? ""} />
      <input name="operationalStatus" type="hidden" value={status} />
      <ScheduleFilterHiddenFields context={scheduleContext} />
      <button type="submit">{label}</button>
    </form>
  );
}

export function ProviderStatusCard({
  provider,
  appointment,
  busy,
  canMutate,
  labels,
  scheduleContext,
}: {
  provider: ScheduleWorkspace["providers"][number];
  appointment?: Appointment;
  busy: boolean;
  canMutate: boolean;
  labels: Record<string, string>;
  scheduleContext: ScheduleFilterContext;
}) {
  return (
    <article className={`provider-status-card ${busy ? "busy" : "ready"}`}>
      <div>
        <strong>{provider.name}</strong>
        <span>{busy ? labels.busy : labels.ready}</span>
      </div>
      <small>{appointment ? appointment.patient : provider.role}</small>
      {canMutate ? (
        <div className="status-toggle-actions">
          <ProviderOperationalStatusForm
            label={labels.busyAction}
            patientId={appointment?.patientId}
            provider={provider}
            scheduleContext={scheduleContext}
            status="BUSY"
          />
          <ProviderOperationalStatusForm
            label={labels.readyAction}
            patientId={appointment?.patientId}
            provider={provider}
            scheduleContext={scheduleContext}
            status="READY"
          />
        </div>
      ) : null}
    </article>
  );
}

function ProviderOperationalStatusForm({
  label,
  patientId,
  provider,
  scheduleContext,
  status,
}: {
  label: string;
  patientId?: string;
  provider: ScheduleWorkspace["providers"][number];
  scheduleContext: ScheduleFilterContext;
  status: "READY" | "BUSY";
}) {
  return (
    <form action={updateProviderOperationalStatusAction}>
      <input name="providerId" type="hidden" value={provider.id} />
      <input name="patientId" type="hidden" value={patientId ?? ""} />
      <input name="operationalStatus" type="hidden" value={status} />
      <ScheduleFilterHiddenFields context={scheduleContext} />
      <button type="submit">{label}</button>
    </form>
  );
}
