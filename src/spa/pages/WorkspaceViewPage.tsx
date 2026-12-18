import { useEffect, useRef, useState } from "react";
import { DentalSuite } from "@/components/DentalSuite";
import type { AccountingWorkspace } from "@/lib/accounting-types";
import type { BillingWorkspace } from "@/lib/billing-types";
import type { ClinicalWorkspace } from "@/lib/clinical-types";
import type { CommunityWorkspace } from "@/lib/community-types";
import type { CrmWorkspace } from "@/lib/crm-types";
import type { DashboardWorkspace } from "@/lib/dashboard-types";
import type { FormsWorkspace } from "@/lib/forms-types";
import type { InventoryWorkspace } from "@/lib/inventory-types";
import type { JourneyRecordsWorkspace } from "@/lib/journey-records-types";
import type { LearningWorkspace } from "@/lib/learning-types";
import type { PatientFilesWorkspace } from "@/lib/patient-files-types";
import type { PatientPortalWorkspace } from "@/lib/patient-portal-types";
import type { PatientWorkspace } from "@/lib/patient-types";
import type { StaffPayrollWorkspace } from "@/lib/payroll-types";
import { canAccessView, type ViewKey } from "@/lib/permissions";
import type { PharmacyWorkspace } from "@/lib/pharmacy-types";
import type { ReportsWorkspace } from "@/lib/reports-types";
import type { ScheduleWorkspace } from "@/lib/schedule-types";
import type { ServicesWorkspace } from "@/lib/services-types";
import type { AppSession } from "@/lib/session";
import type { SettingsWorkspace } from "@/lib/settings-types";
import type { StaffDirectoryMember } from "@/lib/staff-directory";
import type { TaskInboxWorkspace } from "@/lib/task-inbox-types";
import type { TreatmentWorkspace } from "@/lib/treatment-types";
import { fetchRustJson, SpaApiError } from "../api";
import {
  navigateTo,
  usePathname,
  useRefreshVersion,
  useSearchParams,
} from "../shims/next-navigation";

type LoadedWorkspaceState = {
  session: AppSession;
  view: ViewKey;
  staffDirectory: StaffDirectoryMember[];
  accountingWorkspace: AccountingWorkspace | null;
  billingWorkspace: BillingWorkspace | null;
  clinicalWorkspace: ClinicalWorkspace | null;
  communityWorkspace: CommunityWorkspace | null;
  crmWorkspace: CrmWorkspace | null;
  dashboardWorkspace: DashboardWorkspace | null;
  formsWorkspace: FormsWorkspace | null;
  inventoryWorkspace: InventoryWorkspace | null;
  journeyRecordsWorkspace: JourneyRecordsWorkspace | null;
  learningWorkspace: LearningWorkspace | null;
  patientFilesWorkspace: PatientFilesWorkspace | null;
  patientPortalWorkspace: PatientPortalWorkspace | null;
  patientWorkspace: PatientWorkspace | null;
  pharmacyWorkspace: PharmacyWorkspace | null;
  reportsWorkspace: ReportsWorkspace | null;
  scheduleWorkspace: ScheduleWorkspace | null;
  servicesWorkspace: ServicesWorkspace | null;
  settingsWorkspace: SettingsWorkspace | null;
  staffPayrollWorkspace: StaffPayrollWorkspace | null;
  taskInboxWorkspace: TaskInboxWorkspace | null;
  treatmentWorkspace: TreatmentWorkspace | null;
};

export function WorkspaceViewPage({ view }: { view: ViewKey }) {
  const pathname = usePathname();
  const searchParams = useSearchParams();
  const refreshVersion = useRefreshVersion();
  const [loaded, setLoaded] = useState<LoadedWorkspaceState | null>(null);
  const [error, setError] = useState<string | null>(null);
  const requestIdRef = useRef(0);

  const accountingPeriodMonth = searchParams.get("month");
  const journeyPatientId = searchParams.get("patientId");
  const reportsClinicId = searchParams.get("clinicId");
  const reportsFrom = searchParams.get("from");
  const reportsTo = searchParams.get("to");

  useEffect(() => {
    const reqId = ++requestIdRef.current;
    let cancelled = false;

    async function load() {
      try {
        setError(null);
        const me = await fetchRustJson<{ session: AppSession }>("/auth/me");
        if (cancelled || reqId !== requestIdRef.current) return;

        const session = me.session;
        if (!canAccessView(session, view)) {
          navigateTo("/unauthorized", { replace: true });
          return;
        }

        const usesPatientJourney =
          view === "journey" || view === "clinical" || view === "treatment";
        const shouldLoadPatients =
          view === "patients" ||
          usesPatientJourney ||
          view === "billing" ||
          view === "pharmacy" ||
          view === "forms" ||
          view === "crm";

        const preloadedPatientWorkspace =
          usesPatientJourney && shouldLoadPatients
            ? await fetchRustJson<PatientWorkspace>("/workspaces/patients")
            : null;

        if (cancelled || reqId !== requestIdRef.current) return;

        const selectedJourneyPatientId =
          usesPatientJourney && journeyPatientId && preloadedPatientWorkspace?.patients.length
            ? preloadedPatientWorkspace.patients.some((p) => p.id === journeyPatientId)
              ? journeyPatientId
              : null
            : null;
        const journeyScope = selectedJourneyPatientId
          ? { patientId: selectedJourneyPatientId }
          : undefined;
        const scheduleScope =
          usesPatientJourney || view === "schedule" || view === "billing" ? "all" : "today";

        const [
          accountingWorkspace,
          billingWorkspace,
          clinicalWorkspace,
          communityWorkspace,
          crmWorkspace,
          dashboardWorkspace,
          formsWorkspace,
          inventoryWorkspace,
          journeyRecordsWorkspace,
          learningWorkspace,
          patientFilesWorkspace,
          patientPortalWorkspace,
          patientWorkspace,
          pharmacyWorkspace,
          reportsWorkspace,
          scheduleWorkspace,
          servicesWorkspace,
          settingsWorkspace,
          staffPayrollWorkspace,
          taskInboxWorkspace,
          treatmentWorkspace,
          staffDirectory,
        ] = await Promise.all([
          view === "accounting"
            ? fetchRustJson<AccountingWorkspace>("/workspaces/accounting", {
                periodMonth: accountingPeriodMonth,
              })
            : Promise.resolve(null),
          view === "billing" || (usesPatientJourney && canAccessView(session, "billing"))
            ? fetchRustJson<BillingWorkspace>(
                "/workspaces/billing",
                usesPatientJourney ? journeyScope : undefined,
              )
            : Promise.resolve(null),
          usesPatientJourney
            ? fetchRustJson<ClinicalWorkspace>("/workspaces/clinical", journeyScope)
            : Promise.resolve(null),
          view === "community"
            ? fetchRustJson<CommunityWorkspace>("/workspaces/community")
            : Promise.resolve(null),
          view === "crm" || (usesPatientJourney && canAccessView(session, "crm"))
            ? fetchRustJson<CrmWorkspace>(
                "/workspaces/crm",
                usesPatientJourney ? journeyScope : undefined,
              )
            : Promise.resolve(null),
          view === "dashboard"
            ? fetchRustJson<DashboardWorkspace>("/workspaces/dashboard")
            : Promise.resolve(null),
          view === "forms" || (usesPatientJourney && canAccessView(session, "forms"))
            ? fetchRustJson<FormsWorkspace>(
                "/workspaces/forms",
                usesPatientJourney ? journeyScope : undefined,
              )
            : Promise.resolve(null),
          view === "inventory"
            ? fetchRustJson<InventoryWorkspace>("/workspaces/inventory")
            : Promise.resolve(null),
          usesPatientJourney
            ? fetchRustJson<JourneyRecordsWorkspace>("/workspaces/journey", journeyScope)
            : Promise.resolve(null),
          view === "learning"
            ? fetchRustJson<LearningWorkspace>("/workspaces/learning")
            : Promise.resolve(null),
          usesPatientJourney
            ? fetchRustJson<PatientFilesWorkspace>("/workspaces/patient-files", journeyScope)
            : Promise.resolve(null),
          view === "patient-app"
            ? fetchRustJson<PatientPortalWorkspace>("/workspaces/patient-app")
            : Promise.resolve(null),
          preloadedPatientWorkspace
            ? Promise.resolve(preloadedPatientWorkspace)
            : shouldLoadPatients
              ? fetchRustJson<PatientWorkspace>("/workspaces/patients", {
                  includeAmountDue: view === "patients",
                })
              : Promise.resolve(null),
          view === "pharmacy" || (usesPatientJourney && canAccessView(session, "pharmacy"))
            ? fetchRustJson<PharmacyWorkspace>(
                "/workspaces/pharmacy",
                usesPatientJourney ? journeyScope : undefined,
              )
            : Promise.resolve(null),
          view === "reports"
            ? fetchRustJson<ReportsWorkspace>("/workspaces/reports", {
                clinicId: reportsClinicId,
                from: reportsFrom,
                to: reportsTo,
              })
            : Promise.resolve(null),
          view === "schedule" || usesPatientJourney || view === "billing"
            ? fetchRustJson<ScheduleWorkspace>("/workspaces/schedule", {
                scope: scheduleScope,
                patientId: selectedJourneyPatientId ?? undefined,
              })
            : Promise.resolve(null),
          view === "services" || usesPatientJourney || view === "staff"
            ? fetchRustJson<ServicesWorkspace>(
                "/workspaces/services",
                usesPatientJourney ? journeyScope : undefined,
              )
            : Promise.resolve(null),
          view === "settings" || view === "staff"
            ? fetchRustJson<SettingsWorkspace>("/workspaces/settings")
            : Promise.resolve(null),
          view === "staff"
            ? fetchRustJson<StaffPayrollWorkspace>("/workspaces/staff")
            : view === "employee-app"
              ? fetchRustJson<StaffPayrollWorkspace>("/workspaces/staff", { scope: "self" })
              : Promise.resolve(null),
          fetchRustJson<TaskInboxWorkspace>("/workspaces/task-inbox").catch(() => null),
          usesPatientJourney
            ? fetchRustJson<TreatmentWorkspace>("/workspaces/treatment", journeyScope)
            : Promise.resolve(null),
          usesPatientJourney
            ? fetchRustJson<StaffDirectoryMember[]>("/workspaces/staff-directory").catch(() => [])
            : Promise.resolve([]),
        ]);

        if (cancelled || reqId !== requestIdRef.current) return;

        setLoaded({
          session,
          view,
          staffDirectory,
          accountingWorkspace,
          billingWorkspace: usesPatientJourney
            ? scopeWorkspacePatientArrays(billingWorkspace, selectedJourneyPatientId)
            : billingWorkspace,
          clinicalWorkspace: usesPatientJourney
            ? scopeWorkspacePatientArrays(clinicalWorkspace, selectedJourneyPatientId)
            : clinicalWorkspace,
          communityWorkspace,
          crmWorkspace: usesPatientJourney
            ? scopeWorkspacePatientArrays(crmWorkspace, selectedJourneyPatientId)
            : crmWorkspace,
          dashboardWorkspace,
          formsWorkspace: usesPatientJourney
            ? scopeWorkspacePatientArrays(formsWorkspace, selectedJourneyPatientId)
            : formsWorkspace,
          inventoryWorkspace,
          journeyRecordsWorkspace: usesPatientJourney
            ? scopeWorkspacePatientArrays(journeyRecordsWorkspace, selectedJourneyPatientId)
            : journeyRecordsWorkspace,
          learningWorkspace,
          patientFilesWorkspace: usesPatientJourney
            ? scopeWorkspacePatientArrays(patientFilesWorkspace, selectedJourneyPatientId)
            : patientFilesWorkspace,
          patientPortalWorkspace,
          patientWorkspace,
          pharmacyWorkspace: usesPatientJourney
            ? scopeWorkspacePatientArrays(pharmacyWorkspace, selectedJourneyPatientId)
            : pharmacyWorkspace,
          reportsWorkspace,
          scheduleWorkspace: usesPatientJourney
            ? scopeWorkspacePatientArrays(scheduleWorkspace, selectedJourneyPatientId)
            : scheduleWorkspace,
          servicesWorkspace: usesPatientJourney
            ? scopeWorkspacePatientArrays(servicesWorkspace, selectedJourneyPatientId)
            : servicesWorkspace,
          settingsWorkspace,
          staffPayrollWorkspace,
          taskInboxWorkspace,
          treatmentWorkspace: usesPatientJourney
            ? scopeWorkspacePatientArrays(treatmentWorkspace, selectedJourneyPatientId)
            : treatmentWorkspace,
        });
      } catch (err) {
        if (cancelled || reqId !== requestIdRef.current) return;
        if (err instanceof SpaApiError && err.status === 401) {
          const searchStr = searchParams.toString();
          const next = searchStr ? `${pathname}?${searchStr}` : pathname;
          navigateTo(`/login?next=${encodeURIComponent(next)}`, { replace: true });
          return;
        }
        if (err instanceof SpaApiError && err.status === 403) {
          navigateTo("/unauthorized", { replace: true });
          return;
        }
        setError(err instanceof Error ? err.message : "Không thể tải dữ liệu không gian làm việc.");
      }
    }

    void load();
    return () => {
      cancelled = true;
    };
  }, [
    view,
    pathname,
    accountingPeriodMonth,
    journeyPatientId,
    reportsClinicId,
    reportsFrom,
    reportsTo,
    refreshVersion,
    searchParams,
  ]);

  if (error) {
    return (
      <main className="workspace">
        <section className="panel empty-route">
          <p className="eyebrow">Codexdentist</p>
          <h1>Không thể tải không gian làm việc</h1>
          <p>{error}</p>
          <button
            className="primary-button"
            type="button"
            onClick={() => navigateTo(pathname, { replace: true, refresh: true })}
          >
            Thử lại
          </button>
        </section>
      </main>
    );
  }

  if (!loaded || loaded.view !== view) {
    return (
      <main className="workspace" aria-busy="true">
        <section className="panel empty-route">
          <p className="eyebrow">Codexdentist</p>
          <p>Đang tải dữ liệu...</p>
        </section>
      </main>
    );
  }

  return (
    <DentalSuite
      activeView={view}
      staffDirectory={loaded.staffDirectory}
      accountingWorkspace={loaded.accountingWorkspace}
      billingWorkspace={loaded.billingWorkspace}
      clinicalWorkspace={loaded.clinicalWorkspace}
      communityWorkspace={loaded.communityWorkspace}
      crmWorkspace={loaded.crmWorkspace}
      dashboardWorkspace={loaded.dashboardWorkspace}
      formsWorkspace={loaded.formsWorkspace}
      inventoryWorkspace={loaded.inventoryWorkspace}
      journeyRecordsWorkspace={loaded.journeyRecordsWorkspace}
      learningWorkspace={loaded.learningWorkspace}
      patientFilesWorkspace={loaded.patientFilesWorkspace}
      patientPortalWorkspace={loaded.patientPortalWorkspace}
      patientWorkspace={loaded.patientWorkspace}
      pharmacyWorkspace={loaded.pharmacyWorkspace}
      reportsWorkspace={loaded.reportsWorkspace}
      scheduleWorkspace={loaded.scheduleWorkspace}
      servicesWorkspace={loaded.servicesWorkspace}
      settingsWorkspace={loaded.settingsWorkspace}
      session={loaded.session}
      staffPayrollWorkspace={loaded.staffPayrollWorkspace}
      taskInboxWorkspace={loaded.taskInboxWorkspace}
      treatmentWorkspace={loaded.treatmentWorkspace}
    />
  );
}

function scopeWorkspacePatientArrays<T>(workspace: T, patientId: string | null): T {
  if (!workspace || !patientId || typeof workspace !== "object") {
    return workspace;
  }

  const scoped = { ...(workspace as Record<string, unknown>) };
  for (const [key, value] of Object.entries(scoped)) {
    if (!Array.isArray(value)) continue;
    if (key === "patients" && value.some(hasId)) {
      scoped[key] = value.filter((item) => !hasId(item) || item.id === patientId);
      continue;
    }
    if (value.some(hasPatientId)) {
      scoped[key] = value.filter((item) => !hasPatientId(item) || item.patientId === patientId);
    }
  }
  return scoped as T;
}

function hasPatientId(value: unknown): value is { patientId: string | null } {
  return Boolean(
    value &&
      typeof value === "object" &&
      "patientId" in value &&
      typeof (value as { patientId?: unknown }).patientId === "string",
  );
}

function hasId(value: unknown): value is { id: string } {
  return Boolean(
    value &&
      typeof value === "object" &&
      "id" in value &&
      typeof (value as { id?: unknown }).id === "string",
  );
}
