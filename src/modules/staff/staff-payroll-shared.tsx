"use client";

import { useAppLanguage, type Language } from "@/components/AppLanguage";
import { padCodeNumber } from "@/lib/patient-presentation";
import { StatusPill as BaseStatusPill } from "@/shared/ui";

export const uiText: Record<Language, { allClinics: string; clinicScope: string; roles: Record<string, string> }> = {
  vi: {
    allClinics: "Tất cả chi nhánh",
    clinicScope: "Phòng khám",
    roles: {
      OWNER: "Chủ hệ thống",
      AREA_MANAGER: "Quản lý khu vực",
      CLINIC_MANAGER: "Quản lý phòng khám",
      DENTIST: "Nha sĩ",
      HYGIENIST: "Điều dưỡng nha khoa",
      FRONT_DESK: "Lễ tân",
      BILLING: "Thu ngân",
      PATIENT: "Bệnh nhân",
    },
  },
  en: {
    allClinics: "All clinics",
    clinicScope: "Clinic",
    roles: {
      OWNER: "Owner",
      AREA_MANAGER: "Area manager",
      CLINIC_MANAGER: "Clinic manager",
      DENTIST: "Dentist",
      HYGIENIST: "Hygienist",
      FRONT_DESK: "Front desk",
      BILLING: "Billing",
      PATIENT: "Patient",
    },
  },
};

export function workspaceMessageText(message: string | null | undefined, language: Language) {
  if (!message || language !== "vi") return message;

  const viMessages: Record<string, string> = {
    "Chưa có dữ liệu trong phạm vi hiện tại.":
      "Chưa có dữ liệu trong phạm vi hiện tại.",
  };

  return viMessages[message] ?? message;
}

export function noticeText(notice: string | null, language: Language) {
  const notices: Record<string, Record<Language, string>> = {
    "staff-payroll-created": { vi: "Đã tạo bảng lương từ accrual đã phát sinh.", en: "Payroll run created from earned accruals." },
    "staff-payroll-approved": { vi: "Đã duyệt bảng lương.", en: "Payroll run approved." },
    "staff-payroll-paid": { vi: "Đã đánh dấu bảng lương đã chi trả.", en: "Payroll run marked as paid." },
    "staff-payroll-voided": { vi: "Đã hủy bảng lương và trả accrual về trạng thái chờ.", en: "Payroll run voided and accruals released." },
    "staff-payroll-policy-saved": { vi: "Đã lưu preset chính sách lương.", en: "Payroll policy preset saved." },
    "staff-payroll-policy-imported": { vi: "Đã import CSV chính sách lương.", en: "Payroll policy CSV imported." },
    "staff-payroll-policy-import-empty": { vi: "CSV chính sách lương không có dòng hợp lệ.", en: "Payroll policy CSV has no importable rows." },
    "staff-payroll-policy-import-failed": { vi: "Import CSV chính sách lương thất bại.", en: "Payroll policy CSV import failed." },
    "staff-payroll-policy-bad-json": { vi: "JSON override chính sách lương không hợp lệ.", en: "Payroll policy override JSON is invalid." },
    "staff-payroll-run-missing": { vi: "Bảng lương không khả dụng cho thao tác này.", en: "The payroll run is not available for that action." },
    "staff-payroll-overlap": { vi: "Kỳ này đã có bảng lương tính lương cơ bản cho nhân sự được chọn. Hãy hủy bảng lương cũ hoặc bỏ chọn lương cơ bản.", en: "Another payroll run already includes base salary for this period. Void that run or leave out base salary." },
    "staff-payroll-self": { vi: "Bảng lương có lương của chính bạn nên cần chủ phòng khám duyệt và chi trả.", en: "This run includes your own pay, so the clinic owner must approve and pay it." },
    "staff-denied": { vi: "Vai trò này không thể quản lý bảng lương.", en: "This role cannot manage payroll." },
    "staff-payroll-date": { vi: "Chọn kỳ lương hợp lệ.", en: "Select a valid payroll period." },
    "staff-payroll-empty": { vi: "Không có accrual đủ điều kiện trong kỳ này.", en: "No earned accruals were found for that period." },
    "staff-database": { vi: "Chưa lưu được thay đổi. Vui lòng thử lại sau.", en: "The change could not be saved. Please try again." },
    "staff-shift-created": { vi: "Đã tạo ca làm.", en: "Staff shift created." },
    "staff-shift-missing": { vi: "Cần chọn nhân viên, phòng khám, ngày và giờ ca hợp lệ.", en: "Select a staff member, clinic, date, and valid shift time." },
    "staff-profile-missing": { vi: "Không tìm thấy hồ sơ nhân sự trong phạm vi phòng khám này.", en: "The staff profile could not be found in this clinic scope." },
    "staff-attendance-open": { vi: "Nhân viên này đang có log chấm công chưa ra ca.", en: "This staff member already has an open attendance log." },
    "staff-clocked-in": { vi: "Đã ghi nhận vào ca.", en: "Clock-in recorded." },
    "staff-attendance-missing": { vi: "Không tìm thấy log chấm công đang mở.", en: "The open attendance log could not be found." },
    "staff-clocked-out": { vi: "Đã ghi nhận ra ca.", en: "Clock-out recorded." },
    "staff-attendance-adjusted": { vi: "Đã chỉnh công.", en: "Attendance log adjusted." },
    "staff-leave-missing": { vi: "Cần chọn nhân viên và kỳ nghỉ hợp lệ.", en: "Select a staff member and a valid leave period." },
    "staff-leave-created": { vi: "Đã tạo đơn nghỉ phép.", en: "Leave request created." },
    "staff-leave-approved": { vi: "Đã duyệt đơn nghỉ phép.", en: "Leave request approved." },
    "staff-leave-rejected": { vi: "Đã từ chối đơn nghỉ phép.", en: "Leave request rejected." },
  };

  return notice ? notices[notice]?.[language] ?? null : null;
}

export function useNoticeText(notice: string | null) {
  const { language } = useAppLanguage();
  return noticeText(notice, language);
}

export const statusText: Record<Language, Record<string, string>> = {
  vi: {
    DRAFT: "Nháp", APPROVED: "Đã duyệt", PAID: "Đã chi trả", VOIDED: "Đã hủy",
    EARNED: "Đã phát sinh", OPEN: "Đang mở", CLOSED: "Đã đóng", NORMAL: "Bình thường",
    REQUESTED: "Chờ duyệt", REJECTED: "Từ chối", CANCELLED: "Đã hủy",
    OWNER: "Chủ hệ thống", AREA_MANAGER: "Quản lý khu vực", CLINIC_MANAGER: "Quản lý phòng khám",
    DENTIST: "Nha sĩ", HYGIENIST: "Điều dưỡng", FRONT_DESK: "Lễ tân", BILLING: "Thu ngân", PATIENT: "Bệnh nhân",
  },
  en: {},
};

export function displayStatus(status: string, language: Language) {
  return statusText[language][status] ?? status;
}

export function StatusPill({ status }: { status: string }) {
  const { language } = useAppLanguage();
  return <BaseStatusPill label={displayStatus(status, language)} status={status} />;
}

export function vietnamDateKey(value: Date | string | number) {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return "";
  return new Intl.DateTimeFormat("en-CA", { day: "2-digit", month: "2-digit", timeZone: "Asia/Ho_Chi_Minh", year: "numeric" }).format(date);
}

export function isDateKeyInRange(dateKey: string, range: { endKey: string; startKey: string }) {
  return Boolean(dateKey && dateKey >= range.startKey && dateKey <= range.endKey);
}

export function dateKeyToNoonDate(dateKey: string) {
  const [year, month, day] = dateKey.split("-").map(Number);
  return !year || !month || !day ? new Date() : new Date(year, month - 1, day, 12);
}

export function startOfCalendarMonth(dateKey: string) {
  const [year, month] = dateKey.split("-").map(Number);
  return !year || !month ? new Date() : new Date(year, month - 1, 1, 12);
}

export function staffCalendarDayLabel(dateKey: string, language: Language) {
  const [year, month, day] = dateKey.split("-").map(Number);
  if (!year || !month || !day) return dateKey;
  const weekdayIndex = new Date(Date.UTC(year, month - 1, day, 12)).getUTCDay();
  const weekday = language === "vi" ? ["CN", "T2", "T3", "T4", "T5", "T6", "T7"][weekdayIndex] : ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][weekdayIndex];
  return `${weekday} ${String(day).padStart(2, "0")}/${String(month).padStart(2, "0")}`;
}

export function staffCalendarMonthTag(date: Date, language: Language) {
  const months = language === "vi"
    ? ["Thg 1", "Thg 2", "Thg 3", "Thg 4", "Thg 5", "Thg 6", "Thg 7", "Thg 8", "Thg 9", "Thg 10", "Thg 11", "Thg 12"]
    : ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
  return months[date.getMonth()] ?? "";
}

export function vietnamTodayDate() {
  return new Intl.DateTimeFormat("en-CA", { timeZone: "Asia/Ho_Chi_Minh", year: "numeric", month: "2-digit", day: "2-digit" }).format(new Date());
}

export function vietnamInputDateTime(value: string | null) {
  const date = value ? new Date(value) : null;
  if (!date || Number.isNaN(date.getTime())) return { date: "", time: "" };
  const dateKey = vietnamDateKey(date);
  const time = new Intl.DateTimeFormat("en-GB", { hour: "2-digit", minute: "2-digit", hour12: false, timeZone: "Asia/Ho_Chi_Minh" }).format(date);
  return { date: dateKey, time };
}

export function formatServiceInstanceCode(serviceCode: string) {
  const normalized = serviceCode.trim();
  if (/^[A-Z]{2,5}-\d{2,}$/i.test(normalized)) return normalized.toUpperCase();
  const match = normalized.match(/([A-Z]{2,5}).*?(\d{1,4})$/i);
  if (match) return `${match[1].toUpperCase()}-${padCodeNumber(Number(match[2]), 2)}`;
  return normalized.toUpperCase();
}

export function StaffTodayList({
  emptyLabel,
  limit = 5,
  items,
  title,
  tone,
}: {
  emptyLabel: string;
  limit?: number | null;
  items: Array<{
    id: string;
    employeeCode: string;
    fullName: string;
    clinicName: string | null;
  }>;
  title: string;
  tone: "absent" | "future" | "leave" | "pending" | "present";
}) {
  const visibleItems = limit == null ? items : items.slice(0, limit);

  return (
    <div className="staff-today-list">
      <strong>{title}</strong>
      {items.length > 0 ? (
        <div>
          {visibleItems.map((item) => (
            <span className={`staff-today-pill ${tone}`} key={item.id}>
              <span aria-hidden="true" />
              <span>
                {item.fullName}
                <small>
                  {item.employeeCode}
                  {item.clinicName ? ` · ${item.clinicName}` : ""}
                </small>
              </span>
            </span>
          ))}
          {limit != null && items.length > limit ? <small>+{items.length - limit}</small> : null}
        </div>
      ) : (
        <small>{emptyLabel}</small>
      )}
    </div>
  );
}
