import { CalendarDays, ChevronLeft, ChevronRight, X } from "lucide-react";
import { useSearchParams } from "@/shared/navigation/router";
import { useEffect, useMemo, useState } from "react";
import { createAppointmentAction } from "@/spa/actions/schedule";
import { useAppLanguage, type Language } from "@/components/AppLanguage";
import type { Appointment, Clinic } from "@/lib/data";
import type { ScheduleWorkspace } from "@/lib/schedule-types";
import { normalizeSearchText } from "@/shared/search";
import { Button, FilterBar, IconButton, OperationalDialog, WorkspaceNotice } from "@/shared/ui";
import { ScheduleAppointmentRow } from "./AppointmentControls";
import { DayBoard } from "./DayBoard";
import { DayQueue } from "./DayQueue";
import { Desk, type DeskTab } from "./Desk";
import { PatientSearchCombobox, patientMatchesExactSelectorSearch } from "./PatientSearchCombobox";
import { ResourceStatus } from "./ResourceStatus";
import { VisitPanel } from "./VisitPanel";
import { WeekGrid } from "./WeekGrid";
import { minutesLate, placePeople } from "./day-board-model";
import { dateInputRange, rangeAround, rangeKind, shiftRange, vietnamDateInputFromIso, vietnamTimeInputFromIso } from "./schedule-dates";
import { gridResources, maxGridDays, resourceIdOf, type GridSlot, type ScheduleView } from "./schedule-grid-model";
import { displayStatus, noticeText, scheduleLabels, scheduleText } from "./schedule-text";

const scheduleViewKey = "codexdentist:schedule-view";
const scheduleViews: ScheduleView[] = ["chair", "provider", "list"];

function useNoticeText(notice: string | null) {
  const { language } = useAppLanguage();
  return noticeText(notice, language);
}

function workspaceMessageText(message: string | null | undefined, _language: Language) {
  return message;
}

function clinicIsActive(clinic: Pick<Clinic, "active">) {
  return clinic.active !== false;
}

/** The next quarter of an hour: the earliest time that can still be booked. */
const nextQuarter = () => vietnamTimeInputFromIso(new Date(Math.ceil((Date.now() + 60_000) / 900_000) * 900_000).toISOString());

export function ScheduleBoard({
  message,
  notice: givenNotice,
  permittedViews,
  scheduleWorkspace,
  tabs = [],
  visibleAppointments,
  visibleClinics,
}: {
  /** What the screen around the schedule has to say, before what the schedule says itself. */
  message?: string | null;
  notice?: string | null;
  permittedViews: ReadonlySet<string>;
  scheduleWorkspace?: ScheduleWorkspace | null;
  /** What else the pane beside the board can show. */
  tabs?: DeskTab[];
  visibleAppointments: Appointment[];
  visibleClinics: Clinic[];
}) {
  const { language } = useAppLanguage();
  const text = scheduleText[language];
  const searchParams = useSearchParams();
  const labels = scheduleLabels[language];
  const activeVisibleClinics = useMemo(
    () => visibleClinics.filter(clinicIsActive),
    [visibleClinics],
  );
  const visibleClinicIds = useMemo(
    () => new Set(activeVisibleClinics.map((clinic) => clinic.id)),
    [activeVisibleClinics],
  );
  const canMutate = scheduleWorkspace?.canMutate ?? false;
  const ownNotice = useNoticeText(searchParams.get("notice")), notice = givenNotice ?? ownNotice;
  const requestedPatientId = searchParams.get("patientId") ?? "";
  const formClinics = scheduleWorkspace?.clinics.filter(
    (clinic) => visibleClinicIds.has(clinic.id) && clinicIsActive(clinic),
  );
  const formPatients = useMemo(() => scheduleWorkspace?.patients ?? [], [scheduleWorkspace?.patients]);
  const formProviders = scheduleWorkspace?.providers.filter((provider) =>
    provider.clinicIds.some((clinicId) => visibleClinicIds.has(clinicId)),
  );
  const formChairs = scheduleWorkspace?.chairs.filter((chair) =>
    visibleClinicIds.has(chair.clinicId),
  );
  const today = new Intl.DateTimeFormat("en-CA", {
    timeZone: "Asia/Ho_Chi_Minh",
  }).format(new Date());
  const requestedClinicParam = searchParams.get("clinicId") ?? "";
  const requestedClinicFilter =
    requestedClinicParam === "all"
      ? "all"
      : visibleClinicIds.has(requestedClinicParam)
        ? requestedClinicParam
        : "all";
  const requestedDate = searchParams.get("date") ?? today;
  const requestedStartDate = searchParams.get("dateFrom") ?? requestedDate;
  const requestedEndDate = searchParams.get("dateTo") ?? requestedStartDate;
  const requestedProviderFilter = searchParams.get("providerId") ?? "all";
  const requestedStatusFilter = searchParams.get("status") ?? "all";
  const initialCreateClinicId =
    requestedClinicFilter !== "all"
      ? requestedClinicFilter
      : formPatients.find((patient) => patient.id === requestedPatientId)?.clinicId ?? activeVisibleClinics[0]?.id ?? "";
  const [selectedStartDate, setSelectedStartDate] = useState(requestedStartDate);
  const [selectedEndDate, setSelectedEndDate] = useState(requestedEndDate);
  const [createClinicId, setCreateClinicId] = useState(initialCreateClinicId);
  const [clinicFilter, setClinicFilter] = useState(requestedClinicFilter);
  const [providerFilter, setProviderFilter] = useState(requestedProviderFilter);
  const [statusFilter, setStatusFilter] = useState(requestedStatusFilter);
  const [filtersOpen, setFiltersOpen] = useState(false);
  const [view, setView] = useState<ScheduleView>("chair");
  const [dayClinicId, setDayClinicId] = useState("");
  const [openAppointmentId, setOpenAppointmentId] = useState<string | null>(null);
  const [createSlot, setCreateSlot] = useState<GridSlot | null>(null);
  const initialCreatePatient =
    formPatients.find((patient) => patient.id === requestedPatientId) ?? null;
  const [createPatientId, setCreatePatientId] = useState(initialCreatePatient?.id ?? "");
  const [createPatientSearch, setCreatePatientSearch] = useState("");
  const schedulePatientSearchQuery = normalizeSearchText(createPatientSearch.trim());
  const createFormProviders =
    formProviders?.filter((provider) => provider.clinicIds.includes(createClinicId)) ?? [];
  const createSelectedPatient =
    formPatients.find((patient) => patient.id === createPatientId && patient.clinicId === createClinicId) ?? null;
  const formReady = Boolean(
    canMutate &&
      formClinics?.length &&
      formPatients.length &&
      createSelectedPatient &&
      createFormProviders.length,
  );
  const createPatientSearchMatches = formPatients.filter((patient) =>
    patient.clinicId === createClinicId && patientMatchesExactSelectorSearch(patient, schedulePatientSearchQuery),
  );
  const filteredChairs =
    formChairs?.filter((chair) => clinicFilter === "all" || chair.clinicId === clinicFilter) ?? [];
  const filteredProviders =
    formProviders?.filter(
      (provider) => clinicFilter === "all" || provider.clinicIds.includes(clinicFilter),
    ) ?? [];
  const scheduleStartDate =
    selectedStartDate <= selectedEndDate ? selectedStartDate : selectedEndDate;
  const scheduleEndDate =
    selectedStartDate <= selectedEndDate ? selectedEndDate : selectedStartDate;
  const oneDay = scheduleStartDate === scheduleEndDate, isToday = oneDay && scheduleStartDate === today;
  const dayName = new Intl.DateTimeFormat(language === "vi" ? "vi-VN" : "en-GB", { weekday: "long", day: "numeric", month: "numeric", timeZone: "UTC" });
  const shortDate = (value: string) => value.split("-").slice(1).reverse().join("/");
  const scheduleRangeLabel = oneDay ? dayName.format(new Date(`${scheduleStartDate}T00:00:00Z`)) : `${shortDate(scheduleStartDate)} – ${shortDate(scheduleEndDate)}`;
  const shownRange = rangeKind(scheduleStartDate, scheduleEndDate);
  const activeFilterCount = [clinicFilter, providerFilter, statusFilter].filter(
    (value) => value !== "all",
  ).length;
  const rangeDays = dateInputRange(scheduleStartDate, scheduleEndDate).length;
  const showRange = ({ start, end }: { start: string; end: string }) => { setSelectedStartDate(start); setSelectedEndDate(end); };
  const chooseView = (next: ScheduleView) => {
    setView(next);
    try { window.localStorage.setItem(scheduleViewKey, next); } catch { /* Private browsing: the choice lasts for this visit. */ }
  };
  const openCreateDialog = (slot?: GridSlot) => {
    const clinicId = slot?.clinicId ?? (clinicFilter !== "all" ? clinicFilter : createClinicId);
    setCreateClinicId(clinicId);
    setCreateSlot(slot ?? { date: scheduleStartDate, time: scheduleStartDate === today ? nextQuarter() : "09:00" });
  };
  const dayAppointments = visibleAppointments
    .filter((appointment) => {
      const appointmentDate = appointment.startsAt
        ? vietnamDateInputFromIso(appointment.startsAt)
        : today;

      return (
        appointmentDate >= scheduleStartDate &&
        appointmentDate <= scheduleEndDate &&
        (clinicFilter === "all" || appointment.clinicId === clinicFilter) &&
        (providerFilter === "all" || appointment.providerId === providerFilter) &&
        (statusFilter === "all" || appointment.status === statusFilter)
      );
    })
    .sort((left, right) => {
      if (left.startsAt && right.startsAt) {
        return Date.parse(left.startsAt) - Date.parse(right.startsAt);
      }

      return left.time.localeCompare(right.time);
    });
  const activeDayAppointments = dayAppointments.filter(
    (appointment) => appointment.status !== "Cancelled" && appointment.status !== "No-show",
  );
  const scheduleResourceClinics = activeVisibleClinics.filter(
    (clinic) =>
      clinicFilter === "all" ? visibleClinicIds.has(clinic.id) : clinic.id === clinicFilter,
  );
  const bookingReadinessMessage =
    formReady
      ? null
      : !canMutate
        ? labels.bookingDisabled
        : !formClinics?.length
          ? labels.bookingDisabled
          : formPatients.length === 0
            ? labels.bookingDisabled
            : !createSelectedPatient
              ? labels.selectPatientRequired
              : createFormProviders.length === 0
                ? labels.bookingDisabled
                : labels.bookingDisabled;
  // Cancelled and missed visits free their chair, so the grid leaves them to the list unless they are asked for.
  const gridAppointments = statusFilter === "all" ? activeDayAppointments : dayAppointments;
  const gridView = view !== "list" && rangeDays <= maxGridDays ? view : null;
  // A day belongs to one clinic: its chairs side by side. The others are one press away.
  const dayClinics = scheduleResourceClinics.filter((clinic) => filteredChairs.some((chair) => chair.clinicId === clinic.id) || dayAppointments.some((item) => item.clinicId === clinic.id));
  const dayClinic = dayClinics.find((clinic) => clinic.id === dayClinicId)
    ?? dayClinics.find((clinic) => dayAppointments.some((appointment) => appointment.clinicId === clinic.id)) ?? dayClinics[0];
  const shownClinics = gridView && oneDay && dayClinic ? [dayClinic] : scheduleResourceClinics, shownClinicIds = new Set(shownClinics.map((clinic) => clinic.id));
  const shownChairs = filteredChairs.filter((chair) => shownClinicIds.has(chair.clinicId));
  const shownProviders = filteredProviders.filter((provider) => (providerFilter === "all" || provider.id === providerFilter) && provider.clinicIds.some((id) => shownClinicIds.has(id)));
  const shownAppointments = gridAppointments.filter((item) => shownClinicIds.has(item.clinicId));
  const openAppointment = visibleAppointments.find((appointment) => appointment.id === openAppointmentId);
  const createChairs = formChairs?.filter((chair) => chair.clinicId === createClinicId) ?? [];
  const scheduleFilterContext = {
    clinicId: clinicFilter,
    date: scheduleStartDate,
    dateTo: scheduleEndDate,
    providerFilter,
    statusFilter,
  };

  useEffect(() => {
    setSelectedStartDate(requestedStartDate);
    setSelectedEndDate(requestedEndDate);
    setClinicFilter(requestedClinicFilter);
    setProviderFilter(requestedProviderFilter);
    setStatusFilter(requestedStatusFilter);

    if (requestedClinicFilter !== "all") {
      setCreateClinicId(requestedClinicFilter);
    }

    setCreatePatientId((currentPatientId) => {
      if (currentPatientId && formPatients.some((patient) => patient.id === currentPatientId)) {
        return currentPatientId;
      }

      return formPatients.find((patient) => patient.id === requestedPatientId)?.id ?? "";
    });
  }, [
    formPatients,
    requestedClinicFilter,
    requestedEndDate,
    requestedPatientId,
    requestedProviderFilter,
    requestedStartDate,
    requestedStatusFilter,
  ]);

  useEffect(() => {
    try {
      const saved = scheduleViews.find((item) => item === window.localStorage.getItem(scheduleViewKey));
      if (saved) setView(saved);
    } catch { /* Storage can be blocked; the chairs stay the default. */ }
  }, []);

  // Dentists with visits stand first; whoever is free follows, to be booked.
  const works = (id: string) => shownAppointments.some((item) => resourceIdOf(item, "provider") === id);
  const dayColumns = gridView ? gridResources({ appointments: shownAppointments, chairs: shownChairs, onlyInUse: false, providers: shownProviders, unassignedLabel: labels.noChair, view: gridView })
    .sort((left, right) => gridView === "provider" ? Number(works(right.id)) - Number(works(left.id)) : 0) : [];
  const due = scheduleWorkspace?.amountDueByPatient, cautions = scheduleWorkspace?.cautionsByPatient;
  const people = placePeople(shownAppointments, shownChairs, due);
  const waitingCount = isToday ? people.waiting.length + people.paying.length + people.coming.filter((item) => minutesLate(item, Date.now()) > 5 || item.status === "Requested").length
    : shownAppointments.filter((item) => item.status === "Requested").length;
  const deskTabs: DeskTab[] = [
    { id: "people", label: labels.deskPeople, count: waitingCount, content: <DayQueue amountDue={due} appointments={shownAppointments} canMutate={canMutate} chairs={shownChairs} isToday={isToday} language={language} onOpen={setOpenAppointmentId} /> },
    ...tabs,
    { id: "places", label: labels.deskPlaces, content: <ResourceStatus appointments={activeDayAppointments} canMutate={canMutate} chairs={shownChairs} clinics={shownClinics} empty={text.available} labels={labels} providers={shownProviders} scheduleContext={scheduleFilterContext} /> },
  ];

  return (
    <Desk label={labels.deskLabel} tabs={deskTabs} onClose={() => setOpenAppointmentId(null)} openedKey={openAppointment?.id} openedLabel={labels.detailTitle}
      opened={openAppointment ? <VisitPanel amountDue={due?.[openAppointment.patientId]} appointment={openAppointment} appointments={visibleAppointments} canMutate={canMutate} caution={cautions?.[openAppointment.patientId]}
        chairs={formChairs ?? []} language={language} onClose={() => setOpenAppointmentId(null)} patient={formPatients.find((patient) => patient.id === openAppointment.patientId)} permittedViews={permittedViews} scheduleContext={scheduleFilterContext} /> : null}>
      <WorkspaceNotice message={message ?? workspaceMessageText(scheduleWorkspace?.message, language)} notice={notice}/>

      <div className="desk-bar">
        <div className="desk-when">
          <IconButton small label={labels.previousRange} onClick={() => showRange(shiftRange(scheduleStartDate, scheduleEndDate, -1))}><ChevronLeft size={18} /></IconButton>
          <label className="desk-date"><span aria-live="polite">{scheduleRangeLabel}</span>
            <input aria-label={labels.goToDate} type="date" value={scheduleStartDate} onClick={(event) => event.currentTarget.showPicker?.()} onChange={(event) => { if (event.target.value) showRange(rangeAround(shownRange ?? "day", event.target.value)); }} /></label>
          <IconButton small label={labels.nextRange} onClick={() => showRange(shiftRange(scheduleStartDate, scheduleEndDate, 1))}><ChevronRight size={18} /></IconButton>
          {!isToday && <Button onClick={() => showRange(rangeAround("day", today))}>{labels.presetToday}</Button>}
        </div>
        {gridView && oneDay && dayClinics.length > 1 && <select className="desk-clinic" aria-label={text.clinic} value={dayClinic?.id} onChange={(event) => setDayClinicId(event.target.value)}>{dayClinics.map((clinic) => <option key={clinic.id} value={clinic.id}>{clinic.name}</option>)}</select>}
        {isToday && <p className="desk-count">{shownAppointments.length} {labels.visits}</p>}
        <div className="desk-tools">
          <div className="segmented" role="group" aria-label={labels.quickRange}>
            {([["day", labels.rangeDay], ["week", labels.rangeWeek], ["month", labels.rangeMonth]] as const).map(([kind, label]) =>
              <button aria-pressed={shownRange === kind} className={shownRange === kind ? "active" : ""} key={kind} type="button" onClick={() => showRange(rangeAround(kind, scheduleStartDate <= today && today <= scheduleEndDate ? today : scheduleStartDate))}>{label}</button>)}
          </div>
          <div className="segmented schedule-view-switch" role="group" aria-label={text.scheduleView}>
            {([["chair", labels.viewChair], ["provider", labels.viewProvider], ["list", labels.viewList]] as const).map(([key, label]) => (
              <button aria-pressed={view === key} className={view === key ? "active" : ""} key={key} type="button" onClick={() => chooseView(key)}>{label}</button>
            ))}
          </div>
          <FilterBar
            activeCount={activeFilterCount}
            folded
            label={labels.filters}
            onOpenChange={setFiltersOpen}
            open={filtersOpen}
          >
            <label>
              {text.clinic}
              <select value={clinicFilter} onChange={(event) => setClinicFilter(event.target.value)}>
                <option value="all">{labels.allClinics}</option>
                {activeVisibleClinics.map((clinic) => (
                  <option value={clinic.id} key={clinic.id}>
                    {clinic.name}
                  </option>
                ))}
              </select>
            </label>
            <label>
              {labels.dateFrom}
              <input
                type="date"
                value={selectedStartDate}
                onChange={(event) => {
                  setSelectedStartDate(event.target.value);
                }}
              />
            </label>
            <label>
              {labels.dateTo}
              <input
                type="date"
                value={selectedEndDate}
                onChange={(event) => {
                  setSelectedEndDate(event.target.value);
                }}
              />
            </label>
            <label>
              {text.provider}
              <select value={providerFilter} onChange={(event) => setProviderFilter(event.target.value)}>
                <option value="all">{labels.allProviders}</option>
                {filteredProviders.map((provider) => (
                  <option value={provider.id} key={provider.id}>
                    {provider.name}
                  </option>
                ))}
              </select>
            </label>
            <label>
              {labels.status}
              <select value={statusFilter} onChange={(event) => setStatusFilter(event.target.value)}>
                <option value="all">{labels.allStatuses}</option>
                {["Requested", "Confirmed", "Arrived", "In chair", "Completed", "No-show", "Cancelled"].map((status) => (
                  <option value={status} key={status}>
                    {displayStatus(status, language)}
                  </option>
                ))}
              </select>
            </label>
          </FilterBar>
          <Button variant="primary" disabled={!canMutate} onClick={() => openCreateDialog()}><CalendarDays size={16} />{text.createBooking}</Button>
        </div>
      </div>

      {createSlot && (
        <OperationalDialog label={labels.createTitle} onClose={() => setCreateSlot(null)}>
          <form
            action={createAppointmentAction}
            className="progress-modal schedule-create-modal"
            onClick={(event) => event.stopPropagation()}
            onSubmit={() => setCreateSlot(null)}
          >
            <div className="progress-modal-header">
              <div>
                <h3>{labels.createTitle}</h3>
              </div>
              <IconButton
                small
                onClick={() => setCreateSlot(null)}
                label={language === "vi" ? "Đóng" : "Close"}
              >
                <X size={16} />
              </IconButton>
            </div>
            <div className="booking-form modal-form-grid">
              <label>
                {text.clinic}
                <select
                  name="clinicId"
                  value={createClinicId}
                  onChange={(event) => setCreateClinicId(event.target.value)}
                  disabled={!canMutate || !formClinics?.length}
                  required
                >
                  {formClinics?.map((clinic) => (
                    <option value={clinic.id} key={clinic.id}>
                      {clinic.name}
                    </option>
                  ))}
                </select>
              </label>
              <div className="booking-patient-search">
                <span>{text.patient}</span>
                <input name="patientId" type="hidden" value={createSelectedPatient?.id ?? ""} />
                <PatientSearchCombobox
                  disabled={!canMutate || formPatients.length === 0}
                  hideIcon
                  matches={createPatientSearchMatches}
                  noResultsLabel={labels.noMatchingPatients}
                  onQueryChange={(value) => {
                    setCreatePatientSearch(value);
                    setCreatePatientId("");
                  }}
                  onSelect={(patient) => {
                    setCreatePatientId(patient.id);
                    setCreatePatientSearch("");
                  }}
                  placeholder={labels.patientSearchPlaceholder}
                  query={createPatientSearch}
                  selectedPatient={createSelectedPatient}
                  selectLabel={text.patient}
                />
              </div>
              <label>
                {text.provider}
                <select
                  name="providerId"
                  defaultValue={createSlot.providerId}
                  key={`provider-${createClinicId}`}
                  disabled={!canMutate || createFormProviders.length === 0}
                  required
                >
                  {createFormProviders.map((provider) => (
                    <option value={provider.id} key={provider.id}>
                      {provider.name}
                    </option>
                  ))}
                </select>
              </label>
              <label>
                {text.date}
                <input
                  name="date"
                  type="date"
                  defaultValue={createSlot.date}
                  disabled={!canMutate}
                  required
                />
              </label>
              <label>
                {text.start}
                <input
                  name="startTime"
                  type="time"
                  defaultValue={createSlot.time}
                  disabled={!canMutate}
                  required
                />
              </label>
              <label>
                {text.duration}
                <input
                  name="duration"
                  type="number"
                  min="15"
                  max="240"
                  step="15"
                  defaultValue="45"
                  disabled={!canMutate}
                  required
                />
              </label>
              <label>
                {text.chair}
                <select name="chairId" defaultValue={createSlot.chairId ?? ""} key={`chair-${createClinicId}`} disabled={!canMutate}>
                  <option value="">{labels.noChair}</option>
                  {createChairs.map((chair) => <option value={chair.id} key={chair.id}>{chair.name}</option>)}
                </select>
              </label>
              <label className="booking-reason">
                {text.reason}
                <input
                  name="reason"
                  type="text"
                  placeholder={text.reasonPlaceholder}
                  disabled={!canMutate}
                  required
                />
              </label>
            </div>
            <div className="progress-modal-actions">
              <Button
                onClick={() => setCreateSlot(null)}
              >
                {language === "vi" ? "Hủy" : "Cancel"}
              </Button>
              {bookingReadinessMessage ? (
                <span className="booking-readiness" aria-live="polite">
                  {bookingReadinessMessage}
                </span>
              ) : null}
              <Button variant="primary" type="submit" disabled={!formReady}>
                <CalendarDays size={16} />
                {text.createBooking}
              </Button>
            </div>
          </form>
        </OperationalDialog>
      )}

      {gridView && oneDay ? (
        <DayBoard appointments={shownAppointments} cautions={cautions} chairs={shownChairs} date={scheduleStartDate} isToday={isToday} language={language} openId={openAppointmentId} onOpen={setOpenAppointmentId}
          onBook={canMutate && scheduleStartDate >= today ? openCreateDialog : undefined} providers={formProviders ?? []} view={gridView}
          columns={dayColumns} />
      ) : gridView ? (
        <WeekGrid appointments={shownAppointments} canBook={canMutate} chairs={shownChairs} clinics={shownClinics} endDate={scheduleEndDate} labels={labels} language={language} onBook={openCreateDialog}
          onOpen={setOpenAppointmentId} providers={shownProviders} startDate={scheduleStartDate} today={today} view={gridView} />
      ) : <div className="desk-list">
        {view !== "list" ? <p className="schedule-grid-hint">{labels.gridTooWide}</p> : null}
        <div className="schedule-table">
            <div className="schedule-row schedule-row-head">
              <span>{text.time}</span>
              <span>{text.patient}</span>
              <span>{text.provider}</span>
              <span>{text.chair}</span>
              <span>{labels.status}</span>
            </div>
            {dayAppointments.length > 0 ? (
              dayAppointments.map((appointment) => (
                <ScheduleAppointmentRow
                  key={appointment.id}
                  appointment={appointment}
                  chairs={filteredChairs}
                  canMutate={canMutate}
                  labels={labels}
                  language={language}
                  onOpen={setOpenAppointmentId}
                  scheduleContext={scheduleFilterContext}
                />
              ))
            ) : (
              <div className="schedule-empty-row">{text.available}</div>
            )}
        </div>
      </div>}
    </Desk>
  );
}
