import { CalendarDays, ChevronLeft, ChevronRight, Inbox, Search, Stethoscope, X } from "lucide-react";
import { useSearchParams } from "@/shared/navigation/router";
import { useEffect, useMemo, useState } from "react";
import { createAppointmentAction } from "@/spa/actions/schedule";
import { useAppLanguage, type Language } from "@/components/AppLanguage";
import type { Appointment, Clinic, Patient } from "@/lib/data";
import { patientCodeFor } from "@/lib/patient-presentation";
import type { ViewKey } from "@/lib/permissions";
import type { ScheduleWorkspace } from "@/lib/schedule-types";
import { normalizeSearchText } from "@/shared/search";
import { Button, EmptyState, FilterBar, IconButton, OperationalDialog, PanelHeader, WorkspaceNotice } from "@/shared/ui";
import { ScheduleAppointmentRow } from "./AppointmentControls";
import { ChairStatusCard, ProviderStatusCard } from "./ResourceStatusCards";
import { FloorPlan } from "./FloorPlan";
import { ScheduleGrid } from "./ScheduleGrid";
import { VisitActions } from "./VisitActions";
import { dateInputRange, schedulePresetRange, shiftDateInput, vietnamDateInputFromIso, vietnamTimeInputFromIso } from "./schedule-dates";
import { maxGridDays, type GridSlot, type ScheduleView } from "./schedule-grid-model";
import { displayStatus, noticeText, scheduleLabels, scheduleText } from "./schedule-text";

const scheduleViewKey = "codexdentist:schedule-view";
const scheduleViews: ScheduleView[] = ["room", "list", "chair", "provider"];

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

type PatientSearchRecord = Pick<Patient, "id" | "name" | "phone"> & Partial<Pick<Patient, "address" | "age" | "city" | "consent" | "email" | "flags" | "gender" | "guardianName" | "leadSource" | "nationalId" | "patientCode" | "visitReason">>;

function patientSearchDisplayLabel(patient: PatientSearchRecord) {
  return `${patientCodeFor(patient)} - ${patient.name} - ${patient.phone}`;
}

function PatientSearchCombobox({
  disabled = false,
  hideIcon = false,
  matches,
  noResultsLabel,
  onQueryChange,
  onSelect,
  placeholder,
  query,
  selectedPatient,
  selectLabel,
}: {
  disabled?: boolean;
  hideIcon?: boolean;
  matches: PatientSearchRecord[];
  noResultsLabel: string;
  onQueryChange: (value: string) => void;
  onSelect: (patient: PatientSearchRecord) => void;
  placeholder: string;
  query: string;
  selectedPatient?: PatientSearchRecord | null;
  selectLabel: string;
}) {
  const { language } = useAppLanguage();
  const showDropdown = !disabled && query.trim().length > 0 && !selectedPatient;
  return (
    <div className="patient-search-combobox">
      {!hideIcon ? <Search size={15} aria-hidden="true" /> : null}
      <input
        aria-label={selectLabel}
        disabled={disabled}
        onChange={(event) => onQueryChange(event.target.value)}
        placeholder={placeholder}
        type="search"
        value={selectedPatient ? patientSearchDisplayLabel(selectedPatient) : query}
      />
      {selectedPatient && !disabled ? (
        <button aria-label={language === "vi" ? "Xóa tìm kiếm bệnh nhân" : "Clear patient search"} type="button" onClick={() => onQueryChange("")}>
          <X size={14} />
        </button>
      ) : null}
      {showDropdown ? (
        <div className="patient-search-dropdown" role="listbox">
          {matches.length > 0 ? (
            matches.slice(0, 8).map((patient) => (
              <button key={patient.id} type="button" role="option" onMouseDown={(event) => event.preventDefault()} onClick={() => onSelect(patient)}>
                <strong>{patientSearchDisplayLabel(patient)}</strong>
                <span>{[patient.email, patient.address, patient.city].filter(Boolean).join(" \u00b7 ")}</span>
              </button>
            ))
          ) : (
            <div className="patient-search-empty">{noResultsLabel}</div>
          )}
        </div>
      ) : null}
    </div>
  );
}

function patientMatchesExactSelectorSearch(patient: PatientSearchRecord, query: string) {
  if (!query) return true;
  return [patientCodeFor(patient), patient.name, patient.phone, patient.email, patient.nationalId, patient.address, patient.city]
    .filter(Boolean)
    .some((value) => normalizeSearchText(value).includes(query));
}

export function ScheduleBoard({
  permittedViews,
  scheduleWorkspace,
  visibleAppointments,
  visibleClinics,
}: {
  permittedViews?: ReadonlySet<ViewKey>;
  scheduleWorkspace?: ScheduleWorkspace | null;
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
  const notice = useNoticeText(searchParams.get("notice"));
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
  const scheduleRangePresets = [
    { key: "today", label: labels.presetToday },
    { key: "this-week", label: labels.presetThisWeek },
    { key: "last-week", label: labels.presetLastWeek },
    { key: "this-month", label: labels.presetThisMonth },
    { key: "last-month", label: labels.presetLastMonth },
    { key: "custom", label: labels.presetCustom },
  ] as const;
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
  const [scheduleRangePreset, setScheduleRangePreset] = useState<
    (typeof scheduleRangePresets)[number]["key"]
  >("today");
  const [createClinicId, setCreateClinicId] = useState(initialCreateClinicId);
  const [clinicFilter, setClinicFilter] = useState(requestedClinicFilter);
  const [providerFilter, setProviderFilter] = useState(requestedProviderFilter);
  const [statusFilter, setStatusFilter] = useState(requestedStatusFilter);
  const [filtersOpen, setFiltersOpen] = useState(false);
  const [view, setView] = useState<ScheduleView>("room");
  const [roomClinicId, setRoomClinicId] = useState("");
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
  const displayDate = (value: string) => value.split("-").reverse().join("/");
  const scheduleRangeLabel =
    scheduleStartDate === scheduleEndDate
      ? displayDate(scheduleStartDate)
      : `${displayDate(scheduleStartDate)} - ${displayDate(scheduleEndDate)}`;
  // A linked date can differ from the last clicked preset; never highlight a range that is not shown.
  const presetRange = scheduleRangePreset === "custom" ? null : schedulePresetRange(scheduleRangePreset, today);
  const activeRangePreset =
    presetRange?.start === selectedStartDate && presetRange.end === selectedEndDate
      ? scheduleRangePreset
      : "custom";
  const activeFilterCount = [clinicFilter, providerFilter, statusFilter].filter(
    (value) => value !== "all",
  ).length;
  const rangeDays = dateInputRange(scheduleStartDate, scheduleEndDate).length;
  const shiftRange = (direction: 1 | -1) => {
    setSelectedStartDate(shiftDateInput(scheduleStartDate, direction * rangeDays));
    setSelectedEndDate(shiftDateInput(scheduleEndDate, direction * rangeDays));
  };
  const chooseView = (next: ScheduleView) => {
    setView(next);
    try { window.localStorage.setItem(scheduleViewKey, next); } catch { /* Private browsing: the choice lasts for this visit. */ }
  };
  const openCreateDialog = (slot?: GridSlot) => {
    const clinicId = slot?.clinicId ?? (clinicFilter !== "all" ? clinicFilter : createClinicId);
    setCreateClinicId(clinicId);
    setCreateSlot(slot ?? { date: scheduleStartDate, time: scheduleStartDate === today ? nextQuarter() : "09:00" });
  };
  const applyScheduleRangePreset = (preset: (typeof scheduleRangePresets)[number]["key"]) => {
    setScheduleRangePreset(preset);

    if (preset === "custom") {
      setFiltersOpen(true);
      return;
    }

    const range = schedulePresetRange(preset, today);
    setSelectedStartDate(range.start);
    setSelectedEndDate(range.end);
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
  const arrivedAppointments = activeDayAppointments.filter(
    (appointment) => appointment.status === "Arrived",
  );
  const inChairAppointments = activeDayAppointments.filter(
    (appointment) => appointment.status === "In chair",
  );
  const occupiedChairAppointments = visibleAppointments.filter(
    (appointment) =>
      Boolean(appointment.chairId) &&
      appointment.status === "In chair" &&
      (clinicFilter === "all" || appointment.clinicId === clinicFilter),
  );
  const readyChairCount = filteredChairs.filter(
    (chair) =>
      chair.operationalStatus !== "BUSY" &&
      !occupiedChairAppointments.some((appointment) => appointment.chairId === chair.id),
  ).length;
  const readyProviderCount = filteredProviders.filter(
    (provider) => provider.operationalStatus !== "BUSY",
  ).length;
  const scheduleResourceClinics = activeVisibleClinics.filter(
    (clinic) =>
      clinicFilter === "all" ? visibleClinicIds.has(clinic.id) : clinic.id === clinicFilter,
  );
  const groupedChairs = scheduleResourceClinics
    .map((clinic) => {
      const chairs = filteredChairs.filter((chair) => chair.clinicId === clinic.id);
      const readyCount = chairs.filter(
        (chair) =>
          chair.operationalStatus !== "BUSY" &&
          !occupiedChairAppointments.some((appointment) => appointment.chairId === chair.id),
      ).length;

      return {
        clinic,
        chairs,
        readyCount,
      };
    })
    .filter((group) => group.chairs.length > 0 || clinicFilter !== "all");
  const groupedProviders = scheduleResourceClinics
    .map((clinic) => {
      const providers = filteredProviders.filter((provider) =>
        provider.clinicIds.includes(clinic.id),
      );
      const readyCount = providers.filter(
        (provider) => provider.operationalStatus !== "BUSY",
      ).length;

      return {
        clinic,
        providers,
        readyCount,
      };
    })
    .filter((group) => group.providers.length > 0 || clinicFilter !== "all");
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
  const gridView = view !== "list" && view !== "room" && rangeDays <= maxGridDays ? view : null;
  // The floor plan is the clinic as it is now, so it only stands for today; other days read as a list.
  const showsRoom = view === "room" && scheduleStartDate === today && scheduleEndDate === today;
  const roomClinics = scheduleResourceClinics.filter((clinic) => filteredChairs.some((chair) => chair.clinicId === clinic.id));
  const roomClinic = roomClinics.find((clinic) => clinic.id === roomClinicId)
    ?? roomClinics.find((clinic) => dayAppointments.some((appointment) => appointment.clinicId === clinic.id)) ?? roomClinics[0];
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
    } catch { /* Storage can be blocked; the list stays the default. */ }
  }, []);

  return (
    <section className="view-stack">
      <WorkspaceNotice message={workspaceMessageText(scheduleWorkspace?.message, language)} notice={notice}/>

      <div className="service-action-row schedule-toolbar">
        <Button
          variant="primary"
          disabled={!canMutate}
          onClick={() => openCreateDialog()}
        >
          <CalendarDays size={16} />
          {text.createBooking}
        </Button>
        <dl className="schedule-summary">
          <div><dt>{labels.booked}</dt><dd>{dayAppointments.length}</dd></div>
          <div><dt>{labels.waiting}</dt><dd>{arrivedAppointments.length}</dd></div>
          <div><dt>{labels.busy}</dt><dd>{inChairAppointments.length}</dd></div>
        </dl>
        <div className="segmented schedule-view-switch" role="group" aria-label={text.scheduleView}>
          {([["room", labels.viewRoom], ["list", labels.viewList], ["chair", labels.viewChair], ["provider", labels.viewProvider]] as const).map(([key, label]) => (
            <button aria-pressed={view === key} className={view === key ? "active" : ""} key={key} type="button" onClick={() => chooseView(key)}>{label}</button>
          ))}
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
                {canMutate && !createSelectedPatient ? (
                  <small className="field-helper warning">{labels.selectPatientRequired}</small>
                ) : null}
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

      {openAppointment ? (
        <OperationalDialog label={labels.detailTitle} onClose={() => setOpenAppointmentId(null)}>
          <div className="progress-modal schedule-detail-modal" onClick={(event) => event.stopPropagation()} onSubmit={() => setOpenAppointmentId(null)}>
            <div className="progress-modal-header">
              <div><h3>{openAppointment.patient}</h3></div>
              <IconButton small label={language === "vi" ? "Đóng" : "Close"} onClick={() => setOpenAppointmentId(null)}><X size={16} /></IconButton>
            </div>
            <VisitActions appointment={openAppointment} appointments={visibleAppointments} canMutate={canMutate} chairs={formChairs ?? []} labels={labels} scheduleContext={scheduleFilterContext} today={today} />
            <ScheduleAppointmentRow
              appointment={openAppointment}
              chairs={filteredChairs}
              canMutate={canMutate}
              labels={labels}
              language={language}
              scheduleContext={scheduleFilterContext}
              text={text}
            />
          </div>
        </OperationalDialog>
      ) : null}

      <FilterBar
        activeCount={activeFilterCount}
        folded
        label={labels.filters}
        leading={
          <div className="filter-presets" role="group" aria-label={labels.quickRange}>
            {scheduleRangePresets.map((preset) => (
              <button
                className={activeRangePreset === preset.key ? "active" : ""}
                aria-pressed={activeRangePreset === preset.key}
                key={preset.key}
                type="button"
                onClick={() => applyScheduleRangePreset(preset.key)}
              >
                {preset.label}
              </button>
            ))}
          </div>
        }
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
              setScheduleRangePreset("custom");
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
              setScheduleRangePreset("custom");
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

      {showsRoom && roomClinic ? <>
        {roomClinics.length > 1 && <div className="filter-presets" role="group" aria-label={text.clinic}>{roomClinics.map((clinic) =>
          <button key={clinic.id} type="button" className={clinic.id === roomClinic.id ? "active" : ""} aria-pressed={clinic.id === roomClinic.id} onClick={() => setRoomClinicId(clinic.id)}>{clinic.name}</button>)}</div>}
        <FloorPlan amountDue={scheduleWorkspace?.amountDueByPatient} appointments={dayAppointments.filter((appointment) => appointment.clinicId === roomClinic.id)} canMutate={canMutate}
          chairs={filteredChairs.filter((chair) => chair.clinicId === roomClinic.id)} language={language} onOpen={setOpenAppointmentId} permittedViews={permittedViews} providers={formProviders ?? []}
          onBook={canMutate ? (chairId) => openCreateDialog({ date: today, time: nextQuarter(), clinicId: roomClinic.id, chairId }) : undefined} />
      </> : null}

      <section className={showsRoom ? "schedule-ops-layout has-room" : gridView ? "schedule-ops-layout has-grid" : "schedule-ops-layout"}>
        {!showsRoom && <section className="panel schedule-table-panel">
          <PanelHeader icon={CalendarDays} title={labels.booked} action={
            <span className="schedule-range-nav">
              <IconButton small label={labels.previousRange} onClick={() => shiftRange(-1)}><ChevronLeft size={16} /></IconButton>
              <span aria-live="polite">{scheduleRangeLabel}</span>
              <IconButton small label={labels.nextRange} onClick={() => shiftRange(1)}><ChevronRight size={16} /></IconButton>
            </span>
          } />
          {view !== "list" && view !== "room" && !gridView ? <p className="schedule-grid-hint">{labels.gridTooWide}</p> : null}
          {gridView ? (
            <ScheduleGrid
              appointments={gridAppointments}
              canBook={canMutate}
              chairs={filteredChairs}
              clinics={scheduleResourceClinics}
              endDate={scheduleEndDate}
              labels={labels}
              language={language}
              onBook={openCreateDialog}
              onOpen={setOpenAppointmentId}
              providers={providerFilter === "all" ? filteredProviders : filteredProviders.filter((provider) => provider.id === providerFilter)}
              startDate={scheduleStartDate}
              today={today}
              view={gridView}
            />
          ) : <div className="schedule-table">
            <div className="schedule-row schedule-row-head">
              <span>{text.time}</span>
              <span>{text.patient}</span>
              <span>{text.provider}</span>
              <span>{text.chair}</span>
              <span>{labels.status}</span>
              <span>{labels.actions}</span>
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
                  scheduleContext={scheduleFilterContext}
                  text={text}
                />
              ))
            ) : (
              <div className="schedule-empty-row">{text.available}</div>
            )}
          </div>}
        </section>}

        <aside className="schedule-side-stack">
          <details className="panel schedule-availability-details">
            <summary>
              <span>
                <Inbox size={16} />
                <strong>{labels.chairBoard}</strong>
              </span>
              <b>{readyChairCount}/{filteredChairs.length} {labels.chairSummary}</b>
            </summary>
            <div className="schedule-resource-groups schedule-availability-body">
              {groupedChairs.map((group) => (
                <section className="schedule-resource-group" key={group.clinic.id}>
                  <div className="schedule-resource-group-header">
                    <strong>{group.clinic.name}</strong>
                    <span>{group.readyCount}/{group.chairs.length} {labels.chairSummary}</span>
                  </div>
                  <div className="chair-status-grid">
                    {group.chairs.length > 0 ? (
                      group.chairs.map((chair) => {
                        const currentAppointment = occupiedChairAppointments.find(
                          (appointment) => appointment.chairId === chair.id,
                        );

                        return (
                          <ChairStatusCard
                            key={chair.id}
                            chair={chair}
                            appointment={currentAppointment}
                            canMutate={canMutate}
                            labels={labels}
                            scheduleContext={scheduleFilterContext}
                          />
                        );
                      })
                    ) : (
                      <EmptyState label={text.available} />
                    )}
                  </div>
                </section>
              ))}
            </div>
          </details>

          <details className="panel schedule-availability-details">
            <summary>
              <span>
                <Stethoscope size={16} />
                <strong>{labels.doctorBoard}</strong>
              </span>
              <b>{readyProviderCount}/{filteredProviders.length} {labels.providerSummary}</b>
            </summary>
            <div className="schedule-resource-groups schedule-availability-body">
              {groupedProviders.map((group) => (
                <section className="schedule-resource-group" key={group.clinic.id}>
                  <div className="schedule-resource-group-header">
                    <strong>{group.clinic.name}</strong>
                    <span>{group.readyCount}/{group.providers.length} {labels.providerSummary}</span>
                  </div>
                  <div className="provider-status-list">
                    {group.providers.length > 0 ? (
                      group.providers.map((provider) => {
                        const currentAppointment = inChairAppointments.find(
                          (appointment) => appointment.providerId === provider.id,
                        );
                        const providerIsBusy = provider.operationalStatus === "BUSY";

                        return (
                          <ProviderStatusCard
                            key={provider.id}
                            provider={provider}
                            appointment={currentAppointment}
                            busy={providerIsBusy}
                            canMutate={canMutate}
                            labels={labels}
                            scheduleContext={scheduleFilterContext}
                          />
                        );
                      })
                    ) : (
                      <EmptyState label={text.available} />
                    )}
                  </div>
                </section>
              ))}
            </div>
          </details>
        </aside>
      </section>
    </section>
  );
}
