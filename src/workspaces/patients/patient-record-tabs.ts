export type PatientRecordTab = "overview" | "exam" | "treatment" | "pharmacy" | "forms" | "billing" | "files";

type TabLabel = Record<"vi" | "en", string>;

/** The parts that live on the chart page. Their anchors predate the tabs, so saved links keep working. */
export const chartTabs: Array<{ id: PatientRecordTab; anchor: string; label: TabLabel }> = [
  { id: "overview", anchor: "chart-admin", label: { vi: "Tổng quan", en: "Overview" } },
  { id: "exam", anchor: "chart-note", label: { vi: "Khám", en: "Exam" } },
  { id: "treatment", anchor: "chart-odontogram", label: { vi: "Sơ đồ răng & điều trị", en: "Teeth & treatment" } },
  { id: "files", anchor: "chart-timeline", label: { vi: "Diễn biến & tệp", en: "Timeline & files" } },
];

/** Sections that share a tab with another one; a link to them still lands on the right place. */
const sharedSections: Record<string, PatientRecordTab> = { "chart-services": "treatment", "chart-comment": "files" };

/** Parts of the record with a page of their own, in care order, shown before the timeline. */
const pageTabs: Array<{ id: "pharmacy" | "forms" | "billing"; label: TabLabel }> = [
  { id: "pharmacy", label: { vi: "Đơn thuốc", en: "Prescriptions" } },
  { id: "forms", label: { vi: "Biểu mẫu", en: "Forms" } },
  { id: "billing", label: { vi: "Thanh toán", en: "Billing" } },
];

export const defaultChartTab: PatientRecordTab = "exam";

export function chartTabFromHash(hash: string): PatientRecordTab | null {
  const anchor = hash.replace(/^#/, "");
  return chartTabs.find((tab) => tab.anchor === anchor)?.id ?? (Object.hasOwn(sharedSections, anchor) ? sharedSections[anchor] : null);
}

/** Only sections this person may open; the server still checks every page. */
export function patientRecordTabs(patientId: string, permittedViews: ReadonlySet<string>, onChart: boolean) {
  const query = `?patientId=${encodeURIComponent(patientId)}`;
  const tabs: Array<{ id: PatientRecordTab; href: string; label: TabLabel }> = [];
  for (const { anchor, id, label } of chartTabs) {
    if (id === "files") {
      for (const page of pageTabs) if (permittedViews.has(page.id)) tabs.push({ ...page, href: `/${page.id}${query}` });
    }
    if (id === "overview" && permittedViews.has("patients")) tabs.push({ id, href: `/patients${query}`, label });
    else if (permittedViews.has("journey")) tabs.push({ id, href: onChart ? `#${anchor}` : `/journey${query}#${anchor}`, label });
  }
  return tabs;
}
