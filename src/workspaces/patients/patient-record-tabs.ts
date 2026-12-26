export type PatientRecordTab = "overview" | "exam" | "teeth" | "treatment" | "billing" | "files";

type TabLabel = Record<"vi" | "en", string>;

/** The parts that live on the chart page. Their anchors predate the tabs, so saved links keep working. */
export const chartTabs: Array<{ id: PatientRecordTab; anchor: string; label: TabLabel }> = [
  { id: "overview", anchor: "chart-admin", label: { vi: "Tổng quan", en: "Overview" } },
  { id: "exam", anchor: "chart-note", label: { vi: "Khám", en: "Exam" } },
  { id: "teeth", anchor: "chart-odontogram", label: { vi: "Sơ đồ răng", en: "Tooth chart" } },
  { id: "treatment", anchor: "chart-services", label: { vi: "Điều trị", en: "Treatment" } },
  { id: "files", anchor: "chart-timeline", label: { vi: "Diễn biến & tệp", en: "Timeline & files" } },
];

export const defaultChartTab: PatientRecordTab = "exam";

export function chartTabFromHash(hash: string): PatientRecordTab | null {
  const anchor = hash.replace(/^#/, "");
  if (anchor === "chart-comment") return "files";
  return chartTabs.find((tab) => tab.anchor === anchor)?.id ?? null;
}

/** Only sections this person may open; the server still checks every page. */
export function patientRecordTabs(patientId: string, permittedViews: ReadonlySet<string>, onChart: boolean) {
  const query = `?patientId=${encodeURIComponent(patientId)}`;
  const billing = { id: "billing" as const, href: `/billing${query}`, label: { vi: "Thanh toán", en: "Billing" } };
  const tabs: Array<{ id: PatientRecordTab; href: string; label: TabLabel }> = [];
  for (const { anchor, id, label } of chartTabs) {
    if (id === "files" && permittedViews.has("billing")) tabs.push(billing);
    if (id === "overview" && permittedViews.has("patients")) tabs.push({ id, href: `/patients${query}`, label });
    else if (permittedViews.has("journey")) tabs.push({ id, href: onChart ? `#${anchor}` : `/journey${query}#${anchor}`, label });
  }
  return tabs;
}
