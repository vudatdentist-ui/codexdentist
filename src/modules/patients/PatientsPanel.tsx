import { patientCodeFor, patientGenderLabel, patientLeadSourceOptions } from "@/lib/patient-presentation";


import { Button, EmptyState, IconButton, OperationalDialog, PanelHeader, WorkspaceNotice } from "@/shared/ui";

import { ArrowRight, CalendarDays, CreditCard, SquarePen, UserRoundPlus, UsersRound, X } from "lucide-react";
import Link from "@/shared/navigation/Link";
import { useRouter, useSearchParams } from "@/shared/navigation/router";
import { useEffect, useMemo, useRef, useState } from "react";
import {
  createPatientAction,
  updatePatientAction,
  updatePatientConsentAction,
  updatePatientLeadSourceAction,
} from "@/spa/actions/patients";
import { useAppLanguage, type Language } from "@/components/AppLanguage";
import { formatVnd, type Clinic, type Patient } from "@/lib/data";
import type { PatientWorkspace } from "@/lib/patient-types";
import { PatientDirectoryTabs } from "@/workspaces/patients/PatientDirectoryTabs";
import { PatientRecordHeader } from "@/workspaces/patients/PatientRecordHeader";
import type { AppRole } from "@/lib/permissions";


function clinicIsActive(clinic: Pick<Clinic, "active">) {
  return clinic.active !== false;
}

const months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
/** The server writes "31 Dec, 11:15"; Vietnamese screens read "31/12, 11:15". */
const vietnameseDate = (value: string) => value.replace(/^(\d{1,2}) ([A-Z][a-z]{2})\b/, (_, day: string, month: string) => `${day.padStart(2, "0")}/${String(months.indexOf(month) + 1).padStart(2, "0")}`);

function patientVisitLabel(value: string | null | undefined, language: Language) {
  if (value?.trim().toLowerCase() === "no visit") return language === "vi" ? "Chưa ghi nhận lần khám" : "No visit";
  if (!value || /^not booked$/i.test(value)) {
    return language === "vi" ? "Chưa có lịch hẹn" : "Not booked";
  }

  return language === "vi" ? vietnameseDate(value) : value;
}

function workspaceMessageText(message: string | null | undefined, language: Language) {
  if (!message || language !== "vi") return message;

  const viMessages: Record<string, string> = {
    "Chưa có dữ liệu trong phạm vi hiện tại.":
      "Chưa có dữ liệu trong phạm vi hiện tại.",
  };

  return viMessages[message] ?? message;
}

function noticeText(notice: string | null, language: Language) {
  const notices: Record<string, Record<Language, string>> = {
    "patient-created": { vi: "Đã tạo hồ sơ bệnh nhân.", en: "Patient profile created." },
    "patient-updated": { vi: "Đã cập nhật hồ sơ bệnh nhân.", en: "Patient profile updated." },
    "patient-consent-updated": { vi: "Đã cập nhật trạng thái đồng ý.", en: "Patient consent status updated." },
    "patient-source-denied": { vi: "Chỉ quản lý mới được đổi nguồn khách.", en: "Only managers can change patient lead source." },
    "patient-source-reason-required": { vi: "Cần nhập lý do đổi nguồn khách.", en: "A reason is required to change patient lead source." },
    "patient-source-unchanged": { vi: "Nguồn khách không thay đổi.", en: "Patient lead source is unchanged." },
    "patient-source-updated": { vi: "Đã cập nhật nguồn khách.", en: "Patient lead source updated." },
    "patient-denied": { vi: "Vai trò này không thể sửa hồ sơ bệnh nhân.", en: "This role cannot change patient records." },
    "patient-missing": { vi: "Cần nhập họ tên và số điện thoại.", en: "Full name and phone are required." },
    "patient-duplicate-phone": { vi: "Số điện thoại này đã được dùng cho bệnh nhân khác.", en: "Another patient already uses that phone number." },
    "patient-duplicate-national-id": { vi: "Số giấy tờ này đã được dùng cho bệnh nhân khác.", en: "Another patient already uses that national ID." },
    "patient-not-found": { vi: "Không tìm thấy bệnh nhân trong phạm vi phòng khám này.", en: "The patient could not be found in this clinic scope." },
    "patient-clinic-inactive": { vi: "Chọn chi nhánh đang hoạt động khi tạo bệnh nhân.", en: "Choose an active clinic branch for patient intake." },
    "patient-phone-exists": { vi: "Số điện thoại này đã có trong một hồ sơ khác. Người nhà dùng chung số thì ghi thêm sau số, ví dụ 0901234567 (con Nam).", en: "Another record already has this phone number. For family members sharing it, add a note after the number, such as 0901234567 (son Nam)." },
    "patient-national-id-exists": { vi: "Số CCCD này đã có trong một hồ sơ khác.", en: "Another record already has this national ID." },
    "patient-changed-conflict": { vi: "Hồ sơ vừa được người khác sửa nên thay đổi này chưa được lưu. Mở lại hồ sơ rồi sửa tiếp.", en: "Someone else has just changed this record, so your change was not saved. Reopen the record and edit it again." },
    "patient-database": { vi: "Chưa lưu được thay đổi. Vui lòng thử lại sau.", en: "The change could not be saved. Please try again." },
  };

  return notice ? notices[notice]?.[language] ?? null : null;
}

function useNoticeText(notice: string | null) {
  const { language } = useAppLanguage();
  return noticeText(notice, language);
}

function displayStatus(status: string, language: Language) {
  const normalizedStatus = String(status ?? "").toUpperCase();
  const viStatus: Record<string, string> = {
    "NEEDS RENEWAL": "Cần cập nhật",
    PARTIAL: "Đồng ý một phần",
    GRANTED: "\u0110\u00e3 \u0111\u1ed3ng \u00fd",
    PENDING: "Ch\u1edd \u0111\u1ed3ng \u00fd",
    REVOKED: "\u0110\u00e3 thu h\u1ed3i",
    EXPIRED: "H\u1ebft h\u1ea1n",
  };
  const enStatus: Record<string, string> = {
    GRANTED: "Granted",
    PENDING: "Pending",
    REVOKED: "Revoked",
    EXPIRED: "Expired",
  };

  return language === "vi"
    ? viStatus[normalizedStatus] ?? status
    : enStatus[normalizedStatus] ?? status;
}

function normalizePhoneForDuplicate(value: string | null | undefined) {
  return String(value ?? "").replace(/\D/g, "");
}

function patientLeadSourceLabel(source: string | null | undefined, language: Language) {
  const normalizedSource = String(source ?? "WALK_IN").toUpperCase();
  return patientLeadSourceOptions(language).find((option) => option.value === normalizedSource)?.label ?? normalizedSource;
}
export function PatientsPanel({
  patientWorkspace,
  permittedViews,
  role,
  text,
  visibleClinics,
  visiblePatients,
}: {
  patientWorkspace?: PatientWorkspace | null;
  permittedViews: ReadonlySet<string>;
  role: AppRole;
  text: Record<string, string>;
  visibleClinics: Clinic[];
  visiblePatients: Patient[];
}) {
  const { language } = useAppLanguage();
  const router = useRouter();
  const searchParams = useSearchParams();
  const requestedPatientId = searchParams.get("patientId") ?? "";
  const activeVisibleClinics = useMemo(
    () => visibleClinics.filter(clinicIsActive),
    [visibleClinics],
  );
  const activeVisibleClinicIds = useMemo(
    () => new Set(activeVisibleClinics.map((clinic) => clinic.id)),
    [activeVisibleClinics],
  );
  const operationalPatients = useMemo(
    () => visiblePatients.filter((patient) => activeVisibleClinicIds.has(patient.clinicId)),
    [activeVisibleClinicIds, visiblePatients],
  );
  const [selectedPatientId, setSelectedPatientId] = useState(
    operationalPatients.some((patient) => patient.id === requestedPatientId)
      ? requestedPatientId
      : "",
  );
  const [appliedPatientUrlId, setAppliedPatientUrlId] = useState(requestedPatientId);
  const [createPatientModalOpen, setCreatePatientModalOpen] = useState(false);
  const [editPatientModalOpen, setEditPatientModalOpen] = useState(false);
  const patientDetailRef = useRef<HTMLDivElement>(null);
  const [createPatientPhone, setCreatePatientPhone] = useState("");
  const [createPatientEmail, setCreatePatientEmail] = useState("");
  const amountDueByPatient = patientWorkspace?.amountDueByPatient;
  const selectedPatient =
    operationalPatients.find((patient) => patient.id === selectedPatientId) ?? null;
  const canMutate = patientWorkspace?.canMutate ?? false;
  const notice = useNoticeText(searchParams.get("notice"));
  const formClinics = patientWorkspace?.clinics.filter(
    (clinic) => activeVisibleClinicIds.has(clinic.id) && clinicIsActive(clinic),
  );
  const formReady = Boolean(canMutate && formClinics?.length);
  const canGovernLeadSource =
    Boolean(patientWorkspace?.canMutate) &&
    ["OWNER", "AREA_MANAGER", "CLINIC_MANAGER"].includes(role);
  const leadSourceOptions = patientLeadSourceOptions(language);
  const duplicateCreatePatient = operationalPatients.find((patient) => {
    const samePhone =
      createPatientPhone.trim() &&
      normalizePhoneForDuplicate(patient.phone) ===
        normalizePhoneForDuplicate(createPatientPhone);
    const sameEmail =
      createPatientEmail.trim() &&
      patient.email?.toLowerCase() === createPatientEmail.trim().toLowerCase();

    return samePhone || sameEmail;
  });
  const closeCreatePatientModal = () => {
    setCreatePatientModalOpen(false);
    setCreatePatientPhone("");
    setCreatePatientEmail("");
  };
  const selectPatient = (patientId: string) => {
    setSelectedPatientId(patientId);
    setEditPatientModalOpen(false);
    router.replace(`/patients?patientId=${encodeURIComponent(patientId)}`, {
      scroll: false,
    });
    requestAnimationFrame(() => {
      if (window.matchMedia("(max-width: 760px)").matches) {
        patientDetailRef.current?.scrollIntoView({ behavior: "smooth", block: "start" });
      }
    });
  };

  useEffect(() => {
    if (operationalPatients.length === 0) {
      if (selectedPatientId) {
        setSelectedPatientId("");
      }

      return;
    }

    if (requestedPatientId !== appliedPatientUrlId) {
      setAppliedPatientUrlId(requestedPatientId);
      setSelectedPatientId(
        operationalPatients.some((patient) => patient.id === requestedPatientId)
          ? requestedPatientId
          : "",
      );
      setEditPatientModalOpen(false);
      return;
    }

    if (
      selectedPatientId &&
      !operationalPatients.some((patient) => patient.id === selectedPatientId)
    ) {
      setSelectedPatientId("");
    }
  }, [appliedPatientUrlId, operationalPatients, requestedPatientId, selectedPatientId]);

  return (
    <section className="view-stack">
      {selectedPatient ? null : <PatientDirectoryTabs active="list" permittedViews={permittedViews} />}

      <WorkspaceNotice message={workspaceMessageText(patientWorkspace?.message, language)} notice={notice}/>

      <div className="service-action-row">
        <Button
          variant="primary"
          disabled={!canMutate}
          onClick={() => {
            setCreatePatientPhone("");
            setCreatePatientEmail("");
            setCreatePatientModalOpen(true);
          }}
        >
          <UserRoundPlus size={16} aria-hidden="true" />
          {text.createPatient}
        </Button>
      </div>

      {createPatientModalOpen && (
        <OperationalDialog label={text.newPatient} onClose={closeCreatePatientModal}>
          <form
            action={createPatientAction}
            className="progress-modal patient-create-modal"
            onClick={(event) => event.stopPropagation()}
            onSubmit={closeCreatePatientModal}
          >
            <div className="progress-modal-header">
              <div>
                <span>{text.frontDesk}</span>
                <h3>{text.newPatient}</h3>
              </div>
              <IconButton
                small
                onClick={closeCreatePatientModal}
                label={language === "vi" ? "Đóng" : "Close"}
              >
                <X size={16} />
              </IconButton>
            </div>
            <div className="patient-form modal-form-grid">
              <label>
                {text.clinic}
                <select name="clinicId" disabled={!formReady} required>
                  {formClinics?.map((clinic) => (
                    <option value={clinic.id} key={clinic.id}>
                      {clinic.name}
                    </option>
                  ))}
                </select>
              </label>
              <label>
                {text.fullName}
                <input name="fullName" disabled={!formReady} required />
              </label>
              <label>
                {text.leadSource}
                <select name="leadSource" defaultValue="WALK_IN" disabled={!formReady} required>
                  {leadSourceOptions.map((source) => (
                    <option value={source.value} key={source.value}>
                      {source.label}
                    </option>
                  ))}
                </select>
              </label>
              <label>
                {text.phone}
                <input
                  name="phone"
                  disabled={!formReady}
                  onChange={(event) => setCreatePatientPhone(event.target.value)}
                  required
                  value={createPatientPhone}
                />
              </label>
              <label>
                {text.email}
                <input
                  name="email"
                  type="email"
                  disabled={!formReady}
                  onChange={(event) => setCreatePatientEmail(event.target.value)}
                  value={createPatientEmail}
                />
              </label>
              {duplicateCreatePatient ? (
                <div className="patient-wide field-helper warning">
                  {text.duplicateContactWarning} {duplicateCreatePatient.name} ·{" "}
                  {patientCodeFor(duplicateCreatePatient)}
                </div>
              ) : null}
              <label>
                {text.gender}
                <select name="gender" defaultValue="UNKNOWN" disabled={!formReady}>
                  <option value="UNKNOWN">{text.unknown}</option>
                  <option value="FEMALE">{text.female}</option>
                  <option value="MALE">{text.male}</option>
                  <option value="OTHER">{language === "vi" ? "Khác" : "Other"}</option>
                </select>
              </label>
              <label>
                {text.dob}
                <input name="dateOfBirth" type="date" disabled={!formReady} />
              </label>
              <label>
                {text.guardian}
                <input name="guardianName" disabled={!formReady} />
              </label>
              <label>
                {text.nationalId}
                <input name="nationalId" disabled={!formReady} />
              </label>
              <label className="patient-wide">
                {text.address}
                <input name="address" disabled={!formReady} />
              </label>
              <label className="patient-wide">
                {text.visitReason}
                <input
                  name="visitReason"
                  placeholder={text.visitReasonPlaceholder}
                  disabled={!formReady}
                />
              </label>
              <label className="patient-wide">
                {text.medicalAlerts}
                <input
                  name="medicalAlerts"
                  placeholder={text.medicalAlertsPlaceholder}
                  disabled={!formReady}
                />
              </label>
            </div>
            <div className="progress-modal-actions">
              <Button
                onClick={closeCreatePatientModal}
              >
                {language === "vi" ? "Hủy" : "Cancel"}
              </Button>
              <Button variant="primary" type="submit" disabled={!formReady}>
                <UsersRound size={16} />
                {text.createPatient}
              </Button>
            </div>
          </form>
        </OperationalDialog>
      )}

      {selectedPatient ? (
        <div ref={patientDetailRef}>
          <PatientRecordHeader
            active="overview"
            amountDue={amountDueByPatient ? amountDueByPatient[selectedPatient.id] ?? 0 : undefined}
            clinicName={visibleClinics.find((clinic) => clinic.id === selectedPatient.clinicId)?.name}
            patient={selectedPatient}
            permittedViews={permittedViews}
          />
        </div>
      ) : null}

      <section className={selectedPatient ? "content-grid patient-layout has-record" : "content-grid patient-layout"}>
        <section className="panel">
          <PanelHeader icon={UsersRound} title={text.patientRegistry} action={String(operationalPatients.length)} />
          <div className="table-list">
            {operationalPatients.length > 0 ? (
              operationalPatients.map((patient) => (
                <button
                  className={
                    selectedPatient?.id === patient.id ? "table-row active" : "table-row"
                  }
                  key={patient.id}
                  aria-pressed={selectedPatient?.id === patient.id}
                  onClick={() => selectPatient(patient.id)}
                  type="button"
                >
                  <span>
                    <strong>{patient.name}</strong>
                    <small>
                      {patientCodeFor(patient)} · {patient.phone} · {patient.city}
                    </small>
                  </span>
                  <span>{patientVisitLabel(patient.nextVisit, language)}</span>
                  {amountDueByPatient && (
                    <span className="patient-list-balance">
                      {text.amountDue}: {formatVnd(amountDueByPatient[patient.id] ?? 0)}
                    </span>
                  )}
                </button>
              ))
            ) : (
              <EmptyState label={text.empty} />
            )}
          </div>
        </section>

        <section
          className="panel patient-card"
          key={selectedPatient?.id ?? "empty"}
        >
          {selectedPatient ? (
            <>
              <div className="patient-profile-strip">
                <div>
                  <span>{text.phone}</span>
                  <strong>{selectedPatient.phone}</strong>
                </div>
                <div>
                  <span>{text.age}</span>
                  <strong>{selectedPatient.age || text.unknown}</strong>
                </div>
                <div>
                  <span>{text.gender}</span>
                  <strong>{patientGenderLabel(selectedPatient.gender, language)}</strong>
                </div>
                <div>
                  <span>{text.leadSource}</span>
                  <strong>{patientLeadSourceLabel(selectedPatient.leadSource, language)}</strong>
                </div>
                <div>
                  <span>{text.consent}</span>
                  <strong>{displayStatus(selectedPatient.consent, language)}</strong>
                </div>

              </div>

              <div className="patient-operations">
                <div className="chart-header">
                  <strong>{text.operationSummary}</strong>
                </div>
                <div className="patient-operation-strip">
                  <span>
                    <span>{text.lastVisit}</span>
                    <strong>{selectedPatient.lastVisit ? patientVisitLabel(selectedPatient.lastVisit, language) : text.unknown}</strong>
                  </span>
                  <span>
                    <span>{text.nextVisit}</span>
                    <strong>{patientVisitLabel(selectedPatient.nextVisit, language)}</strong>
                  </span>
                  <span>
                    <span>{text.treatmentProgress}</span>
                    <strong>{selectedPatient.treatmentProgress}%</strong>
                  </span>
                </div>
                <div className="patient-quick-actions" aria-label={text.quickActions}>
                  <Link
                    className="primary-button"
                    href={`/journey?patientId=${encodeURIComponent(selectedPatient.id)}`}
                  >
                    {text.openJourney}<ArrowRight size={16} aria-hidden="true" />
                  </Link>
                  {permittedViews.has("billing") ? <Link
                    className="secondary-button"
                    href={`/billing?patientId=${encodeURIComponent(selectedPatient.id)}`}
                  >
                    <CreditCard size={16} aria-hidden="true" />{text.openBilling}
                  </Link> : null}
                  <Link
                    className="secondary-button"
                    href={`/schedule?patientId=${encodeURIComponent(selectedPatient.id)}`}
                  >
                    <CalendarDays size={16} aria-hidden="true" />{text.openSchedule}
                  </Link>
                  <Button
                    className="patient-edit-action"
                    disabled={!formReady}
                    onClick={() => setEditPatientModalOpen(true)}
                  >
                    <SquarePen size={16} aria-hidden="true" />
                    {text.editProfile}
                  </Button>
                </div>
              </div>

              <details className="patient-secondary-details">
                <summary>
                  <strong>{text.consent}</strong>
                  <span>
                    {text.consentVersion} {selectedPatient.consentVersion ?? text.unknown} ·{" "}
                    {text.consentSigned} {selectedPatient.consentSignedAt ?? text.noConsentDate}
                  </span>
                </summary>
                <form key={selectedPatient.id} className="consent-actions" action={updatePatientConsentAction}>
                  <input type="hidden" name="patientId" value={selectedPatient.id} />
                  <input type="hidden" name="reminderEmail" value={selectedPatient.email ?? ""} />
                  <input type="hidden" name="status" value={selectedPatient.reminderEnabled ? "REVOKED" : "GRANTED"} />
                  <span>{language === "vi" ? "Email nhắc lịch" : "Appointment emails"} · {selectedPatient.email || (language === "vi" ? "Chưa có email" : "No email")}</span>
                  <button type="submit" disabled={!formReady || !selectedPatient.email}>
                    {selectedPatient.reminderEnabled
                      ? (language === "vi" ? "Ngừng gửi nhắc lịch" : "Stop reminders")
                      : (language === "vi" ? "Xác nhận bệnh nhân đồng ý nhận nhắc lịch" : "Confirm patient opted in")}
                  </button>
                </form>
                <div className="consent-actions">
                  <form action={updatePatientConsentAction}>
                    <input name="patientId" type="hidden" value={selectedPatient.id} />
                    <input name="status" type="hidden" value="GRANTED" />
                    <button type="submit" disabled={!formReady}>
                      {text.grantConsent}
                    </button>
                  </form>
                  <form action={updatePatientConsentAction}>
                    <input name="patientId" type="hidden" value={selectedPatient.id} />
                    <input name="status" type="hidden" value="EXPIRED" />
                    <button type="submit" disabled={!formReady}>
                      {text.needsRenewal}
                    </button>
                  </form>
                </div>
                {selectedPatient.consentHistory?.length ? (
                  <div className="patient-consent-history">
                    <strong>{text.consentHistory}</strong>
                    <div className="table-list compact">
                      {selectedPatient.consentHistory.map((consent) => (
                        <div className="table-row" key={consent.id}>
                          <span>
                            <strong>{displayStatus(consent.status, language)}</strong>
                            <small>
                              {text.consentVersion} {consent.version} ·{" "}
                              {text.consentChannel} {consent.channel}
                            </small>
                          </span>
                          <span>
                            {text.consentRecorded} {consent.recordedAt}
                          </span>
                          <span>
                            {text.consentSigned} {consent.signedAt ?? text.noConsentDate}
                          </span>
                        </div>
                      ))}
                    </div>
                  </div>
                ) : null}
              </details>

              {editPatientModalOpen ? (
                <OperationalDialog label={text.editProfile} onClose={() => setEditPatientModalOpen(false)}>
                  <div
                    className="progress-modal patient-profile-modal"
                    onClick={(event) => event.stopPropagation()}
                  >
                    <div className="progress-modal-header">
                      <div>
                        <span>{patientCodeFor(selectedPatient)}</span>
                        <h3>{text.editProfile}</h3>
                      </div>
                      <IconButton
                        small
                        onClick={() => setEditPatientModalOpen(false)}
                        label={language === "vi" ? "Đóng" : "Close"}
                      >
                        <X size={16} />
                      </IconButton>
                    </div>

                    <form
                      action={updatePatientLeadSourceAction}
                      className="patient-edit-form patient-source-form"
                      onSubmit={() => setEditPatientModalOpen(false)}
                    >
                      <input name="patientId" type="hidden" value={selectedPatient.id} />
                      <label>
                        {text.leadSourceGovernance}
                        <select
                          name="leadSource"
                          defaultValue={selectedPatient.leadSource ?? "WALK_IN"}
                          disabled={!canGovernLeadSource}
                        >
                          {leadSourceOptions.map((source) => (
                            <option value={source.value} key={source.value}>
                              {source.label}
                            </option>
                          ))}
                        </select>
                      </label>
                      <label>
                        {text.leadSourceReason}
                        <input
                          name="reason"
                          placeholder={text.leadSourceReasonPlaceholder}
                          disabled={!canGovernLeadSource}
                          required
                        />
                      </label>
                      <Button type="submit" disabled={!canGovernLeadSource}>
                        {text.saveLeadSource}
                      </Button>
                      <small>{text.leadSourceLocked}</small>
                    </form>

                    <form
                      action={updatePatientAction}
                      className="patient-edit-form"
                      onSubmit={() => setEditPatientModalOpen(false)}
                    >
                      <input name="patientId" type="hidden" value={selectedPatient.id} />
                      <input name="expectedUpdatedAt" type="hidden" value={selectedPatient.updatedAt ?? ""} />
                      <label>
                        {text.clinic}
                        <select
                          name="clinicId"
                          defaultValue={selectedPatient.clinicId}
                          disabled={!formReady}
                          required
                        >
                          {formClinics?.map((clinic) => (
                            <option value={clinic.id} key={clinic.id}>
                              {clinic.name}
                            </option>
                          ))}
                        </select>
                      </label>
                      <label>
                        {text.fullName}
                        <input
                          name="fullName"
                          defaultValue={selectedPatient.name}
                          disabled={!formReady}
                          required
                        />
                      </label>
                      <label>
                        {text.phone}
                        <input
                          name="phone"
                          defaultValue={selectedPatient.phone}
                          disabled={!formReady}
                          required
                        />
                      </label>
                      <label>
                        {text.email}
                        <input
                          name="email"
                          type="email"
                          defaultValue={selectedPatient.email ?? ""}
                          disabled={!formReady}
                        />
                      </label>
                      <label>
                        {text.gender}
                        <select
                          name="gender"
                          defaultValue={selectedPatient.gender ?? "UNKNOWN"}
                          disabled={!formReady}
                        >
                          <option value="UNKNOWN">{text.unknown}</option>
                          <option value="FEMALE">{text.female}</option>
                          <option value="MALE">{text.male}</option>
                          <option value="OTHER">{language === "vi" ? "Khác" : "Other"}</option>
                        </select>
                      </label>
                      <label>
                        {text.dob}
                        <input
                          name="dateOfBirth"
                          type="date"
                          defaultValue={selectedPatient.dateOfBirth ?? ""}
                          disabled={!formReady}
                        />
                      </label>
                      <label>
                        {text.guardian}
                        <input
                          name="guardianName"
                          defaultValue={selectedPatient.guardianName ?? ""}
                          disabled={!formReady}
                        />
                      </label>
                      <label>
                        {text.nationalId}
                        <input
                          name="nationalId"
                          defaultValue={selectedPatient.nationalId ?? ""}
                          disabled={!formReady}
                        />
                      </label>
                      <label>
                        {text.address}
                        <input
                          name="address"
                          defaultValue={selectedPatient.address ?? ""}
                          disabled={!formReady}
                        />
                      </label>
                      <label className="patient-wide">
                        {text.visitReason}
                        <textarea
                          name="visitReason"
                          defaultValue={selectedPatient.visitReason ?? ""}
                          placeholder={text.visitReasonPlaceholder}
                          disabled={!formReady}
                        />
                      </label>
                      <label className="patient-wide">
                        {text.medicalAlerts}
                        <textarea
                          name="medicalAlerts"
                          defaultValue={selectedPatient.flags.join(", ")}
                          disabled={!formReady}
                        />
                      </label>
                      <div className="progress-modal-actions patient-wide">
                        <Button
                          onClick={() => setEditPatientModalOpen(false)}
                        >
                          {language === "vi" ? "Hủy" : "Cancel"}
                        </Button>
                        <Button variant="primary" type="submit" disabled={!formReady}>
                          {text.saveProfile}
                        </Button>
                      </div>
                    </form>
                  </div>
                </OperationalDialog>
              ) : null}
            </>
          ) : (
            <EmptyState
              label={
                operationalPatients.length > 0
                  ? language === "vi"
                    ? "Chọn một bệnh nhân trong danh sách để xem hồ sơ."
                    : "Select a patient from the list to view the profile."
                  : text.empty
              }
            />
          )}
        </section>
      </section>

    </section>
  );
}
