import type { ViewKey } from "@/lib/permissions";

export type StoryLanguage = "vi" | "en";
type WorkspaceChapter = "day" | "care" | "practice" | "team";
type Copy = Record<StoryLanguage, string>;
type Story = { chapter: WorkspaceChapter; label: Copy; title: Copy };
const c = (vi: string, en: string): Copy => ({ vi, en });
const s = (chapter: WorkspaceChapter, label: Copy, title = label): Story => ({ chapter, label, title });
const patients = c("Bệnh nhân", "Patients");

export const workspaceChapters = {
  day: { title: c("Ngày làm việc", "The working day") },
  care: { title: c("Hành trình chăm sóc", "Continuity of care") },
  practice: { title: c("Vận hành phòng khám", "The practice") },
  team: { title: c("Cùng đội ngũ", "The team") },
};

export const workspaceStories: Record<ViewKey, Story> = {
  dashboard: s("day", c("Hôm nay", "Today")),
  schedule: s("day", c("Lịch hẹn", "Appointments")),
  patients: s("care", patients),
  journey: s("care", c("Hành trình điều trị", "Care journey"), patients),
  clinical: s("care", c("Khám tại ghế", "Chairside care"), patients),
  treatment: s("care", c("Kế hoạch điều trị", "Treatment plans"), patients),
  billing: s("care", c("Thanh toán", "Payments"), patients),
  crm: s("care", c("Chăm sóc sau hẹn", "Follow-up care")),
  "patient-app": s("care", c("Cổng bệnh nhân", "Patient portal")),
  accounting: s("practice", c("Sổ thu chi", "Practice accounts")),
  reports: s("practice", c("Báo cáo", "Reports")),
  services: s("practice", c("Danh mục dịch vụ", "Service catalogue")),
  inventory: s("practice", c("Vật tư & thiết bị", "Supplies & equipment")),
  pharmacy: s("care", c("Đơn thuốc", "Prescriptions")),
  forms: s("care", c("Biểu mẫu & đồng thuận", "Forms & consent")),
  staff: s("team", c("Nhân sự & tiền lương", "People & payroll")),
  "employee-app": s("day", c("Ca làm của tôi", "My shift")),
  learning: s("team", c("Học tập", "Learning")),
  community: s("team", c("Trao đổi nội bộ", "Team conversations")),
  settings: s("practice", c("Thiết lập", "Settings")),
  lab: s("care", c("Ca labo", "Lab cases")),
  sterilization: s("practice", c("Vô trùng dụng cụ", "Sterilization")),
};
export const workspaceNavigation: ReadonlyArray<{ chapter: WorkspaceChapter; views: readonly ViewKey[] }> = [
  { chapter: "day", views: ["dashboard", "schedule", "employee-app"] },
  { chapter: "care", views: ["patients", "journey", "lab", "billing", "crm", "pharmacy", "forms", "patient-app"] },
  { chapter: "practice", views: ["services", "inventory", "sterilization", "accounting", "reports", "settings"] },
  { chapter: "team", views: ["staff", "learning", "community"] },
];
/** Screens of one patient's record: reached from the patient list, not from the menu. */
export const patientRecordViews: readonly ViewKey[] = ["journey", "clinical", "treatment", "billing"];
/** The menu entry a screen belongs to. */
export function menuViewFor(view: ViewKey, permitted: ReadonlySet<ViewKey>): ViewKey {
  // The home screen is the schedule of the day itself, so whoever has both finds them in one place.
  if (view === "schedule" && permitted.has("dashboard")) return "dashboard";
  if (!patientRecordViews.includes(view)) return view;
  if (permitted.has("patients")) return "patients";
  return view === "billing" ? view : "journey";
}
const searchWords: Partial<Record<ViewKey, Copy>> = { patients: c("Hồ sơ", "Records") };

// Everyday destinations per kind of work, in the order they are used. They decide what
// the menu shows first and never grant access: every list is intersected with permissions.
const everydayViews = {
  manager: ["dashboard", "patients", "accounting", "reports", "staff", "settings"],
  clinical: ["schedule", "patients", "lab", "pharmacy", "forms", "employee-app"],
  frontDesk: ["schedule", "patients", "crm", "forms", "employee-app"],
  billing: ["patients", "services", "employee-app"],
  patient: ["patient-app"],
} satisfies Record<string, readonly ViewKey[]>;

export function everydayWorkspaceViews(permitted: ReadonlySet<ViewKey>): ViewKey[] {
  const work = permitted.has("dashboard") ? "manager"
    : permitted.has("pharmacy") ? "clinical"
      : permitted.has("schedule") ? "frontDesk"
        : permitted.has("billing") ? "billing" : "patient";
  return everydayViews[work].filter(view => permitted.has(view));
}

/** One or two words under an icon, for the rail and for the phone's bottom bar. */
const shortcutLabels: Partial<Record<ViewKey, Copy>> = {
  crm: c("Sau hẹn", "Follow-up"), forms: c("Biểu mẫu", "Forms"), services: c("Dịch vụ", "Services"),
  "employee-app": c("Ca làm", "Shift"), "patient-app": c("Của tôi", "My care"),
  schedule: c("Lịch hẹn", "Schedule"), staff: c("Nhân sự", "People"), accounting: c("Thu chi", "Accounts"),
  inventory: c("Vật tư", "Supplies"), sterilization: c("Vô trùng", "Sterile"), lab: c("Labo", "Lab"),
  community: c("Trao đổi", "Team"),
};
export const shortViewLabel = (view: ViewKey, language: StoryLanguage) => (shortcutLabels[view] ?? workspaceStories[view].label)[language];
/** Up to four phone shortcuts; the fifth slot always opens the complete menu. */
export function workspaceShortcuts(permitted: ReadonlySet<ViewKey>, language: StoryLanguage) {
  return everydayWorkspaceViews(permitted).slice(0, 4)
    .map(view => ({ view, label: shortViewLabel(view, language) }));
}
export function viewFromPath(path: string): ViewKey | undefined {
  const segment = path.split(/[?#]/, 1)[0].split("/").filter(Boolean)[0];
  return segment && Object.hasOwn(workspaceStories, segment) ? segment as ViewKey : undefined;
}
export function normalizeWorkspaceSearch(value: string): string {
  return value.normalize("NFD").replace(/\p{M}/gu, "").replace(/[đĐ]/g, "d").toLowerCase().trim();
}
/** Browsing shows one entry per record; searching also finds its parts by name. */
export function visibleWorkspaceNavigation(permitted: ReadonlySet<ViewKey>, language: StoryLanguage, query = "") {
  const search = normalizeWorkspaceSearch(query);
  return workspaceNavigation.map(group => ({ ...group,
    views: group.views.filter(view => permitted.has(view) && (search
      ? normalizeWorkspaceSearch(`${workspaceStories[view].label[language]} ${searchWords[view]?.[language] ?? ""}`).includes(search)
      : menuViewFor(view, permitted) === view)),
  })).filter(group => group.views.length > 0);
}
