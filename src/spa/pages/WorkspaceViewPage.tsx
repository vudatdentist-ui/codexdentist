import { useEffect, useRef, useState } from "react";
import { DentalSuite } from "@/components/DentalSuite";
import { WorkspaceStatusBanner } from "@/components/WorkspaceStatusBanner";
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
import { clearCachedSession, getCachedSession, setCachedSession } from "../session-cache";
import {
  navigateTo,
  usePathname,
  useRefreshVersion,
  useSearchParams,
} from "@/shared/navigation/router";
import { Button } from "@/shared/ui";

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

const workspaceCache = new Map<string, LoadedWorkspaceState>();
let lastLoadedState: LoadedWorkspaceState | null = null;

function makeCacheKey(
  view: ViewKey,
  accountingPeriodMonth: string | null,
  journeyPatientId: string | null,
  reportsClinicId: string | null,
  reportsFrom: string | null,
  reportsTo: string | null,
): string {
  return [
    view,
    accountingPeriodMonth ?? "",
    journeyPatientId ?? "",
    reportsClinicId ?? "",
    reportsFrom ?? "",
    reportsTo ?? "",
  ].join("|");
}

function clearWorkspaceCache() {
  workspaceCache.clear();
  lastLoadedState = null;
  clearCachedSession();
}

export function WorkspaceViewPage({ view }: { view: ViewKey }) {
  const pathname = usePathname();
  const searchParams = useSearchParams();
  const refreshVersion = useRefreshVersion();
  const accountingPeriodMonth = searchParams.get("month");
  const journeyPatientId = searchParams.get("patientId");
  const reportsClinicId = searchParams.get("clinicId");
  const reportsFrom = searchParams.get("from");
  const reportsTo = searchParams.get("to");

  const cacheKey = makeCacheKey(
    view,
    accountingPeriodMonth,
    journeyPatientId,
    reportsClinicId,
    reportsFrom,
    reportsTo,
  );

  const [loaded, setLoaded] = useState<LoadedWorkspaceState | null>(
    () => workspaceCache.get(cacheKey) ?? lastLoadedState,
  );
  const [isTransitioning, setIsTransitioning] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const requestIdRef = useRef(0);

  useEffect(() => {
    const reqId = ++requestIdRef.current;
    let cancelled = false;

    const cachedEntry = workspaceCache.get(cacheKey);
    if (cachedEntry) {
      setLoaded(cachedEntry);
    }
    setIsTransitioning(true);

    async function load() {
      try {
        setError(null);
        let session: AppSession;
        let mePromise: Promise<{ session: AppSession }> | null = null;
        const existingSession = getCachedSession();

        if (existingSession && refreshVersion === 0) {
          session = existingSession;
          mePromise = fetchRustJson<{ session: AppSession }>("/auth/me");
        } else {
          const me = await fetchRustJson<{ session: AppSession }>("/auth/me");
          if (cancelled || reqId !== requestIdRef.current) return;
          session = me.session;
          if (setCachedSession(session)) {
            workspaceCache.clear();
            lastLoadedState = null;
          }
        }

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
        // Prescriptions, forms and money of one patient are read for that patient, not picked out of the latest ones.
        const recordScope =
          (view === "pharmacy" || view === "forms" || view === "billing") && journeyPatientId
            ? { patientId: journeyPatientId }
            : journeyScope;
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
                recordScope,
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
                recordScope,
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
                  includeAmountDue: view === "patients" || (view !== "billing" && Boolean(recordScope)),
                })
              : Promise.resolve(null),
          view === "pharmacy" || (usesPatientJourney && canAccessView(session, "pharmacy"))
            ? fetchRustJson<PharmacyWorkspace>(
                "/workspaces/pharmacy",
                recordScope,
              )
            : Promise.resolve(null),
          view === "reports"
            ? fetchRustJson<ReportsWorkspace>("/workspaces/reports", {
                clinicId: reportsClinicId,
                from: reportsFrom,
                to: reportsTo,
              })
            : Promise.resolve(null),
          view === "schedule" || usesPatientJourney || view === "billing" || (view === "dashboard" && canAccessView(session, "schedule"))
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

        if (mePromise) {
          const freshMe = await mePromise;
          if (cancelled || reqId !== requestIdRef.current) return;
          session = freshMe.session;
          if (setCachedSession(session)) {
            workspaceCache.clear();
            lastLoadedState = null;
          }
          if (!canAccessView(session, view)) {
            navigateTo("/unauthorized", { replace: true });
            return;
          }
        }

        const nextState: LoadedWorkspaceState = {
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
        };

        if (workspaceCache.size >= 24 && !workspaceCache.has(cacheKey)) {
          const oldestKey = workspaceCache.keys().next().value;
          if (oldestKey !== undefined) {
            workspaceCache.delete(oldestKey);
          }
        }
        workspaceCache.set(cacheKey, nextState);
        lastLoadedState = nextState;
        setLoaded(nextState);
        setIsTransitioning(false);
      } catch (err) {
        if (cancelled || reqId !== requestIdRef.current) return;
        setIsTransitioning(false);
        if (err instanceof SpaApiError && err.status === 401) {
          clearWorkspaceCache();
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
    cacheKey,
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
          <Button
            variant="primary"
            onClick={() => navigateTo(pathname, { replace: true, refresh: true })}
          >
            Thử lại
          </Button>
        </section>
      </main>
    );
  }

  if (!loaded) {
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
    <>
      {isTransitioning && loaded.view !== view ? (
        <div
          aria-hidden="true"
          style={{
            position: "fixed",
            top: 0,
            left: 0,
            right: 0,
            height: "2.5px",
            zIndex: 9999,
            background: "linear-gradient(90deg, #0f766e 0%, #2dd4bf 50%, #0f766e 100%)",
            opacity: 0.9,
            pointerEvents: "none",
          }}
        />
      ) : null}
      <WorkspaceStatusBanner session={loaded.session} />
      <DentalSuite
        activeView={loaded.view}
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
    </>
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
