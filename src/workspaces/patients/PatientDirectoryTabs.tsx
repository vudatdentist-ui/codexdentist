import Link from "@/shared/navigation/Link";
import { useAppLanguage } from "@/components/AppLanguage";

const labels = {
  vi: { list: "Danh sách bệnh nhân", payments: "Thu tiền", tabs: "Danh sách theo việc" },
  en: { list: "All patients", payments: "Payments", tabs: "Lists by task" },
};

/** The two ways into a record: everyone, or the people the cashier is following. */
export function PatientDirectoryTabs({ active, permittedViews }: { active: "list" | "payments"; permittedViews: ReadonlySet<string> }) {
  const text = labels[useAppLanguage().language];
  if (!permittedViews.has("patients") || !permittedViews.has("billing")) return null;
  return (
    <nav className="patient-directory-tabs" aria-label={text.tabs}>
      <Link aria-current={active === "list" ? "page" : undefined} href="/patients">{text.list}</Link>
      <Link aria-current={active === "payments" ? "page" : undefined} href="/billing">{text.payments}</Link>
    </nav>
  );
}
