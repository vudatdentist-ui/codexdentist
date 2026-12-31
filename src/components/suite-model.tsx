import { usePathname, useRouter, useSearchParams } from "@/shared/navigation/router";
import { useEffect, useLayoutEffect, useMemo, useState } from "react";
import { readBrowserStorage, writeBrowserStorage } from "@/shared/browser/storage";
import { resolvePatientSelection } from "@/workspaces/patients/patient-selection-state";
import { type Language } from "@/components/AppLanguage";
import { accessibleViews, type ViewKey } from "@/lib/permissions";
import type { PatientWorkspace } from "@/lib/patient-types";
import type { PatientPortalWorkspace } from "@/lib/patient-portal-types";
import type { PatientFilesWorkspace } from "@/lib/patient-files-types";
import type { PharmacyWorkspace } from "@/lib/pharmacy-types";
import type { CrmWorkspace } from "@/lib/crm-types";
import type { InventoryWorkspace } from "@/lib/inventory-types";
import type { JourneyRecordsWorkspace } from "@/lib/journey-records-types";
import type { LearningWorkspace } from "@/lib/learning-types";
import type { StaffPayrollWorkspace } from "@/lib/payroll-types";
import type { FormsWorkspace } from "@/lib/forms-types";
import type { ReportsWorkspace } from "@/lib/reports-types";
import type { ScheduleWorkspace } from "@/lib/schedule-types";
import type { ServicesWorkspace } from "@/lib/services-types";
import type { SettingsWorkspace } from "@/lib/settings-types";
import type { StaffDirectoryMember } from "@/lib/staff-directory";
import type { AppSession } from "@/lib/session";
import type { AccountingWorkspace } from "@/lib/accounting-types";
import type { BillingWorkspace } from "@/lib/billing-types";
import type { ClinicalWorkspace as ClinicalWorkspaceData } from "@/lib/clinical-types";
import type { CommunityWorkspace as CommunityWorkspaceData } from "@/lib/community-types";
import type { DashboardWorkspace } from "@/lib/dashboard-types";
import type { TreatmentWorkspace } from "@/lib/treatment-types";
import type { TaskInboxWorkspace } from "@/lib/task-inbox-types";
import { languageStorageKey, chainScopeStorageKey, uiText, JourneyReceipt, initialLanguage, saveActionScrollState, restoreActionScrollState, shouldKeepActionNotice, patientCodeFor, PatientSearchRecord, patientSearchMatches, normalizeSearchText, matchesChartSearch } from "./suite-shared";
export function useDentalSuiteModel({ activeView, staffDirectory = [], accountingWorkspace, billingWorkspace, clinicalWorkspace, communityWorkspace, crmWorkspace, dashboardWorkspace, formsWorkspace, inventoryWorkspace, journeyRecordsWorkspace, learningWorkspace, patientFilesWorkspace, patientPortalWorkspace, patientWorkspace, pharmacyWorkspace, reportsWorkspace, scheduleWorkspace, servicesWorkspace, settingsWorkspace, session, staffPayrollWorkspace, taskInboxWorkspace, treatmentWorkspace, }: {
    activeView: ViewKey;
    staffDirectory?: StaffDirectoryMember[];
    accountingWorkspace?: AccountingWorkspace | null;
    billingWorkspace?: BillingWorkspace | null;
    clinicalWorkspace?: ClinicalWorkspaceData | null;
    communityWorkspace?: CommunityWorkspaceData | null;
    crmWorkspace?: CrmWorkspace | null;
    dashboardWorkspace?: DashboardWorkspace | null;
    formsWorkspace?: FormsWorkspace | null;
    inventoryWorkspace?: InventoryWorkspace | null;
    journeyRecordsWorkspace?: JourneyRecordsWorkspace | null;
    learningWorkspace?: LearningWorkspace | null;
    patientFilesWorkspace?: PatientFilesWorkspace | null;
    patientPortalWorkspace?: PatientPortalWorkspace | null;
    patientWorkspace?: PatientWorkspace | null;
    pharmacyWorkspace?: PharmacyWorkspace | null;
    reportsWorkspace?: ReportsWorkspace | null;
    scheduleWorkspace?: ScheduleWorkspace | null;
    servicesWorkspace?: ServicesWorkspace | null;
    settingsWorkspace?: SettingsWorkspace | null;
    session: AppSession;
    staffPayrollWorkspace?: StaffPayrollWorkspace | null;
    taskInboxWorkspace?: TaskInboxWorkspace | null;
    treatmentWorkspace?: TreatmentWorkspace | null;
}) {
    const router = useRouter();
    const pathname = usePathname();
    const routeSearchParams = useSearchParams();
    const routeSearchParamString = routeSearchParams.toString();
    const requestedPatientId = routeSearchParams.get("patientId") ?? "";
    const requestedPatientRouteKey = `${activeView}:${requestedPatientId}`;
    const [appliedRoutePatientId, setAppliedRoutePatientId] = useState("");
    const [language, setLanguage] = useState<Language>(initialLanguage);
    const [languageLoaded, setLanguageLoaded] = useState(false);
    const t = uiText[language];
    const [journeyChartSearch, setJourneyChartSearch] = useState("");
    const [billingSearch, setBillingSearch] = useState("");
    const [patientLookupSearch, setPatientLookupSearch] = useState("");
    const [patientFilterId, setPatientFilterId] = useState("all");
    const [chainScopeId, setChainScopeId] = useState("all");
    const [journeySelectedPatientId, setJourneySelectedPatientId] = useState("");
    const [journeyPatientMenuOpen, setJourneyPatientMenuOpen] = useState(false);
    const [journeySearchShowsSelectedPatientLabel, setJourneySearchShowsSelectedPatientLabel,] = useState(true);
    const journeyReceipts: JourneyReceipt[] = [];
    const journeyInvoiceIds = useMemo(() => new Set<string>(), []);
    useEffect(() => {
        const saveFromEvent = (event: Event) => {
            const target = event.target;
            if (target instanceof HTMLFormElement ||
                (target instanceof HTMLElement && target.closest("form"))) {
                saveActionScrollState(pathname);
            }
        };
        document.addEventListener("submit", saveFromEvent, true);
        document.addEventListener("change", saveFromEvent, true);
        document.addEventListener("click", saveFromEvent, true);
        return () => {
            document.removeEventListener("submit", saveFromEvent, true);
            document.removeEventListener("change", saveFromEvent, true);
            document.removeEventListener("click", saveFromEvent, true);
        };
    }, [pathname]);
    useLayoutEffect(() => {
        restoreActionScrollState(pathname);
        const animationFrame = window.requestAnimationFrame(() => restoreActionScrollState(pathname));
        const timeout = window.setTimeout(() => restoreActionScrollState(pathname), 160);
        return () => {
            window.cancelAnimationFrame(animationFrame);
            window.clearTimeout(timeout);
        };
    }, [pathname, routeSearchParamString]);
    useEffect(() => {
        const notice = routeSearchParams.get("notice");
        if (!notice || shouldKeepActionNotice(notice)) {
            return;
        }
        const nextParams = new URLSearchParams(routeSearchParamString);
        nextParams.delete("notice");
        const nextQuery = nextParams.toString();
        const clearNotice = () => router.replace(nextQuery ? `${pathname}?${nextQuery}` : pathname, {
            scroll: false,
        });
        if (notice === "task-created") {
            const timeout = window.setTimeout(clearNotice, 5000);
            return () => window.clearTimeout(timeout);
        }
        clearNotice();
    }, [pathname, routeSearchParams, routeSearchParamString, router]);
    useEffect(() => {
        const storedLanguage = readBrowserStorage("local", languageStorageKey) === "en" ? "en" : "vi";
        setLanguage(storedLanguage);
        setChainScopeId(readBrowserStorage("local", chainScopeStorageKey) || "all");
        setLanguageLoaded(true);
    }, []);
    useEffect(() => {
        if (!languageLoaded) {
            return;
        }
        writeBrowserStorage("local", languageStorageKey, language);
    }, [language, languageLoaded]);
    useEffect(() => {
        if (!languageLoaded) {
            return;
        }
        writeBrowserStorage("local", chainScopeStorageKey, chainScopeId);
    }, [chainScopeId, languageLoaded]);
    const sessionClinics = useMemo(() => session.clinics.map((clinic) => ({
        ...clinic,
        chainId: null,
        chainName: null,
        chairs: 0,
        doctors: 0,
        todayVisits: 0,
        utilization: 0,
        production: 0,
        collection: 0,
        pendingClaims: 0,
    })), [session.clinics]);
    const availableClinics = useMemo(() => {
        const allowedClinicIds = new Set(session.clinicIds);
        const clinicSource = patientWorkspace?.clinics ??
            scheduleWorkspace?.clinics ??
            settingsWorkspace?.clinics.map((clinic) => ({
                ...clinic,
                chairs: 0,
                doctors: 0,
                todayVisits: 0,
                utilization: 0,
                production: 0,
                collection: 0,
                pendingClaims: 0,
            })) ??
            dashboardWorkspace?.clinicSummaries.map((clinic) => ({
                id: clinic.clinicId,
                chainId: clinic.chainId,
                chainName: clinic.chainName,
                name: clinic.name,
                city: clinic.city,
                chairs: clinic.chairs,
                doctors: clinic.providers,
                todayVisits: clinic.todayAppointments,
                utilization: clinic.utilization,
                production: clinic.production,
                collection: clinic.collectedToday,
                pendingClaims: 0,
            })) ??
            sessionClinics;
        return clinicSource.filter((clinic) => allowedClinicIds.has(clinic.id));
    }, [
        patientWorkspace?.clinics,
        scheduleWorkspace?.clinics,
        settingsWorkspace?.clinics,
        dashboardWorkspace?.clinicSummaries,
        session.clinicIds,
        sessionClinics,
    ]);
    const chainOptions = useMemo(() => {
        const fromSettings = settingsWorkspace?.chains
            .filter((chain) => chain.active)
            .map((chain) => ({ id: chain.id, name: chain.name })) ?? [];
        const chains = new Map(fromSettings.map((chain) => [chain.id, chain.name]));
        for (const clinic of availableClinics) {
            if (clinic.chainId) {
                chains.set(clinic.chainId, clinic.chainName ?? chains.get(clinic.chainId) ?? clinic.chainId);
            }
        }
        return Array.from(chains, ([id, name]) => ({ id, name })).sort((left, right) => left.name.localeCompare(right.name));
    }, [availableClinics, settingsWorkspace?.chains]);
    useEffect(() => {
        if (chainScopeId !== "all" &&
            !chainOptions.some((chain) => chain.id === chainScopeId)) {
            setChainScopeId("all");
        }
    }, [chainOptions, chainScopeId]);
    const permittedViews = useMemo(() => new Set(accessibleViews(session)), [session]);
    const visibleClinics = useMemo(() => chainScopeId === "all"
        ? availableClinics
        : availableClinics.filter((clinic) => clinic.chainId === chainScopeId), [availableClinics, chainScopeId]);
    const visibleClinicIds = useMemo(() => new Set(visibleClinics.map((clinic) => clinic.id)), [visibleClinics]);
    const appointmentSource = useMemo(() => scheduleWorkspace?.appointments ?? [], [scheduleWorkspace?.appointments]);
    const visibleAppointments = useMemo(() => appointmentSource.filter((appointment) => visibleClinicIds.has(appointment.clinicId)), [appointmentSource, visibleClinicIds]);
    const patientSource = useMemo(() => patientWorkspace?.patients ?? clinicalWorkspace?.patients ?? [], [patientWorkspace?.patients, clinicalWorkspace?.patients]);
    const visiblePatients = useMemo(() => patientWorkspace || clinicalWorkspace
        ? patientSource
        : patientSource.filter((patient) => visibleClinicIds.has(patient.clinicId)), [clinicalWorkspace, patientSource, patientWorkspace, visibleClinicIds]);
    const schedulePatientById = useMemo(() => {
        const patients = new Map<string, PatientSearchRecord>();
        for (const patient of visiblePatients) {
            patients.set(patient.id, patient);
        }
        for (const patient of scheduleWorkspace?.patients ?? []) {
            if (!patients.has(patient.id)) {
                patients.set(patient.id, patient);
            }
        }
        return patients;
    }, [scheduleWorkspace?.patients, visiblePatients]);
    const usesJourneyControls = activeView === "journey" || activeView === "clinical" || activeView === "treatment";
    const usesSharedPatientFilter = activeView === "schedule" || activeView === "patients" || activeView === "billing";
    // Prescriptions and forms opened for one patient are a section of that record.
    const recordPatientId = activeView === "pharmacy" || activeView === "forms" ? requestedPatientId : "";
    // The home screen finds anybody by name and opens the record.
    const findsPatients = activeView === "dashboard" && permittedViews.has("patients") && Boolean(scheduleWorkspace);
    const hasTopbarControls = usesJourneyControls || usesSharedPatientFilter || findsPatients;
    const exactPatientFilter = usesSharedPatientFilter &&
        patientFilterId !== "all" &&
        visiblePatients.some((patient) => patient.id === patientFilterId)
        ? patientFilterId
        : "";
    const exactPatient = exactPatientFilter
        ? visiblePatients.find((patient) => patient.id === exactPatientFilter)
        : undefined;
    const journeyChartSearchQuery = normalizeSearchText(journeyChartSearch.trim());
    const billingTopbarSearchQuery = normalizeSearchText(billingSearch.trim());
    const patientLookupSearchQuery = normalizeSearchText(patientLookupSearch.trim());
    const journeyRecordPatientId = visiblePatients.some(patient => patient.id === journeySelectedPatientId) ? journeySelectedPatientId : "";
    const journeySelectionState = resolvePatientSelection({
        available: patientWorkspace?.source === "database",
        patientIds: visiblePatients.map(patient => patient.id),
        selectedPatientId: journeyRecordPatientId,
        requestedPatientId,
    });
    const journeySelectedPatient = journeySelectionState === "ready"
        ? visiblePatients.find(patient => patient.id === journeyRecordPatientId) ?? null
        : null;
    const journeyPatientSearchMatches = patientSearchMatches(visiblePatients, journeyChartSearchQuery);
    const selectJourneyPatient = (patient: PatientSearchRecord) => {
        setJourneySelectedPatientId(patient.id);
        setJourneyChartSearch("");
        setJourneySearchShowsSelectedPatientLabel(true);
        router.push(`/journey?patientId=${encodeURIComponent(patient.id)}`);
    };
    const openPatientRoute = (view: "patients" | "billing", patientId: string) => {
        setJourneyPatientMenuOpen(false);
        router.push(patientId ? `/${view}?patientId=${encodeURIComponent(patientId)}` : `/${view}`);
    };
    const billingPatientSearchMatches = patientSearchMatches(visiblePatients, billingTopbarSearchQuery);
    const billingSelectedPatient = patientFilterId === "all"
        ? undefined
        : visiblePatients.find((patient) => patient.id === patientFilterId);
    const patientLookupSearchMatches = patientSearchMatches(findsPatients ? scheduleWorkspace?.patients ?? [] : visiblePatients, patientLookupSearchQuery);
    const selectedSharedPatient = patientFilterId === "all"
        ? undefined
        : visiblePatients.find((patient) => patient.id === patientFilterId);
    const treatmentSource = useMemo(() => treatmentWorkspace?.plans ?? [], [treatmentWorkspace?.plans]);
    const visiblePlans = useMemo(() => treatmentWorkspace
        ? treatmentSource
        : treatmentSource.filter((plan) => visibleClinicIds.has(plan.clinicId)), [treatmentSource, treatmentWorkspace, visibleClinicIds]);
    const invoiceSource = useMemo(() => billingWorkspace?.invoices ?? [], [billingWorkspace?.invoices]);
    const visibleInvoices = useMemo(() => invoiceSource.filter((invoice) => visibleClinicIds.has(invoice.clinicId)), [invoiceSource, visibleClinicIds]);
    const patientScopedPatients = exactPatientFilter
        ? visiblePatients.filter((patient) => patient.id === exactPatientFilter)
        : visiblePatients;
    const patientScopedAppointments = exactPatientFilter
        ? visibleAppointments.filter((appointment) => appointment.patientId === exactPatientFilter)
        : visibleAppointments;
    const scheduleScopedAppointments = activeView === "schedule" && patientLookupSearchQuery
        ? patientScopedAppointments.filter((appointment) => {
            const patient = schedulePatientById.get(appointment.patientId);
            return matchesChartSearch(patientLookupSearchQuery, [
                appointment.patient,
                appointment.provider,
                appointment.procedure,
                appointment.room,
                appointment.status,
                appointment.time,
                patient?.name,
                patient?.phone,
                patient ? patientCodeFor(patient) : null,
                patient?.email,
                patient?.nationalId,
                patient?.address,
            ]);
        })
        : patientScopedAppointments;
    const patientScopedInvoices = exactPatientFilter
        ? visibleInvoices.filter((invoice) => invoice.patientId === exactPatientFilter ||
            (exactPatient && invoice.patient === exactPatient.name))
        : visibleInvoices;
    useEffect(() => {
        if (visiblePatients.length === 0) {
            if (journeySelectedPatientId) {
                setJourneySelectedPatientId("");
                setJourneySearchShowsSelectedPatientLabel(false);
            }
            return;
        }
        if (usesJourneyControls &&
            requestedPatientRouteKey !== appliedRoutePatientId &&
            visiblePatients.some((patient) => patient.id === requestedPatientId)) {
            setAppliedRoutePatientId(requestedPatientRouteKey);
            setJourneySelectedPatientId(requestedPatientId);
            setJourneyChartSearch("");
            setJourneySearchShowsSelectedPatientLabel(true);
            return;
        }
        if (journeySelectedPatientId &&
            !visiblePatients.some((patient) => patient.id === journeySelectedPatientId)) {
            setJourneySelectedPatientId("");
            setJourneySearchShowsSelectedPatientLabel(false);
        }
    }, [
        appliedRoutePatientId,
        journeySelectedPatientId,
        requestedPatientId,
        requestedPatientRouteKey,
        usesJourneyControls,
        visiblePatients,
    ]);
    useEffect(() => {
        if (usesSharedPatientFilter &&
            requestedPatientRouteKey !== appliedRoutePatientId) {
            setAppliedRoutePatientId(requestedPatientRouteKey);
            setPatientFilterId(visiblePatients.some((patient) => patient.id === requestedPatientId) ? requestedPatientId : "all");
            setBillingSearch("");
            setPatientLookupSearch("");
            return;
        }
        if (patientFilterId !== "all" &&
            !visiblePatients.some((patient) => patient.id === patientFilterId)) {
            setPatientFilterId("all");
        }
    }, [
        appliedRoutePatientId,
        patientFilterId,
        requestedPatientId,
        requestedPatientRouteKey,
        usesSharedPatientFilter,
        visiblePatients,
    ]);
    const production = visibleClinics.reduce((total, clinic) => total + clinic.production, 0);
    const collection = visibleClinics.reduce((total, clinic) => total + clinic.collection, 0);
    const todayVisits = visibleClinics.reduce((total, clinic) => total + clinic.todayVisits, 0);
    const utilization = Math.round(visibleClinics.reduce((total, clinic) => total + clinic.utilization, 0) /
        Math.max(visibleClinics.length, 1));
    return { activeView, recordPatientId, staffDirectory, accountingWorkspace, billingWorkspace, clinicalWorkspace, communityWorkspace, crmWorkspace, dashboardWorkspace, formsWorkspace, inventoryWorkspace, journeyRecordsWorkspace, learningWorkspace, patientFilesWorkspace, patientPortalWorkspace, patientWorkspace, pharmacyWorkspace, reportsWorkspace, scheduleWorkspace, servicesWorkspace, settingsWorkspace, session, staffPayrollWorkspace, taskInboxWorkspace, treatmentWorkspace, language, setLanguage, t, journeyChartSearch, setJourneyChartSearch, billingSearch, setBillingSearch, patientLookupSearch, setPatientLookupSearch, patientFilterId, setPatientFilterId, chainScopeId, setChainScopeId, journeyPatientMenuOpen, setJourneyPatientMenuOpen, journeySearchShowsSelectedPatientLabel, setJourneySearchShowsSelectedPatientLabel, journeyReceipts, journeyInvoiceIds, chainOptions, permittedViews, visibleClinics, visibleClinicIds, visibleAppointments, visiblePatients, usesJourneyControls, hasTopbarControls, journeyRecordPatientId, journeySelectedPatient, journeyPatientSearchMatches, selectJourneyPatient, openPatientRoute, billingPatientSearchMatches, billingSelectedPatient, patientLookupSearchMatches, selectedSharedPatient, visiblePlans, visibleInvoices, patientScopedPatients, patientScopedAppointments, scheduleScopedAppointments, patientScopedInvoices, production, collection, todayVisits, utilization };
}
export type DentalSuiteModel = ReturnType<typeof useDentalSuiteModel>;
