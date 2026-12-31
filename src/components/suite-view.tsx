import { AiNativeAssistant } from "@/modules/dashboard/AiNativeAssistant";
import { PanelRightOpen } from "lucide-react";
import { LanguageContext } from "@/components/AppLanguage";
import { AppSidebar, AppTopbar } from "@/components/AppShell";
import { viewRoutes } from "@/lib/permissions";
import { Dashboard, ScheduleBoard, PatientsPanel, PatientJourneyPanel, BillingPanel, AccountingPanel, CrmPanel, ReportsPanel, CommunityPanel, PatientAppPanel, EmployeeAppPanel, ServicesPanel, PharmacyPanel, FormsPanel, InventoryPanel, LearningPanel, StaffPayrollPanel, SettingsPanel, workspaceText, titleFor, PatientSearchCombobox, JourneyPatientMenu, journeyTopbarText, billingTopbarText } from "./suite-shared";
import type { DentalSuiteModel } from "./suite-model";
import { PatientRecordSection } from "@/modules/patients/PatientRecordSection";
import { Button } from "@/shared/ui";
export function DentalSuiteView(model: Pick<DentalSuiteModel, "recordPatientId" | "language" | "t" | "activeView" | "permittedViews" | "chainOptions" | "chainScopeId" | "taskInboxWorkspace" | "setChainScopeId" | "setPatientFilterId" | "setLanguage" | "session" | "hasTopbarControls" | "usesJourneyControls" | "setJourneyPatientMenuOpen" | "journeyChartSearch" | "setJourneyChartSearch" | "setJourneySearchShowsSelectedPatientLabel" | "journeyPatientSearchMatches" | "journeySelectedPatient" | "journeyRecordPatientId" | "journeySearchShowsSelectedPatientLabel" | "selectJourneyPatient" | "visibleAppointments" | "billingWorkspace" | "visibleClinics" | "openPatientRoute" | "journeyPatientMenuOpen" | "visiblePatients" | "billingSearch" | "setBillingSearch" | "billingPatientSearchMatches" | "billingSelectedPatient" | "patientFilterId" | "patientLookupSearch" | "setPatientLookupSearch" | "patientLookupSearchMatches" | "selectedSharedPatient" | "collection" | "production" | "todayVisits" | "utilization" | "patientScopedAppointments" | "dashboardWorkspace" | "scheduleWorkspace" | "scheduleScopedAppointments" | "patientWorkspace" | "clinicalWorkspace" | "crmWorkspace" | "formsWorkspace" | "journeyRecordsWorkspace" | "patientFilesWorkspace" | "pharmacyWorkspace" | "servicesWorkspace" | "staffDirectory" | "treatmentWorkspace" | "journeyReceipts" | "visibleInvoices" | "visiblePlans" | "journeyInvoiceIds" | "visibleClinicIds" | "patientScopedInvoices" | "patientScopedPatients" | "accountingWorkspace" | "reportsWorkspace" | "communityWorkspace" | "patientPortalWorkspace" | "staffPayrollWorkspace" | "inventoryWorkspace" | "learningWorkspace" | "settingsWorkspace">) {
    const { recordPatientId, language, t, activeView, permittedViews, chainOptions, chainScopeId, taskInboxWorkspace, setChainScopeId, setPatientFilterId, setLanguage, session, hasTopbarControls, usesJourneyControls, setJourneyPatientMenuOpen, journeyChartSearch, setJourneyChartSearch, setJourneySearchShowsSelectedPatientLabel, journeyPatientSearchMatches, journeySelectedPatient, journeyRecordPatientId, journeySearchShowsSelectedPatientLabel, selectJourneyPatient, visibleAppointments, billingWorkspace, visibleClinics, openPatientRoute, journeyPatientMenuOpen, visiblePatients, billingSearch, setBillingSearch, billingPatientSearchMatches, billingSelectedPatient, patientFilterId, patientLookupSearch, setPatientLookupSearch, patientLookupSearchMatches, selectedSharedPatient, collection, production, todayVisits, utilization, patientScopedAppointments, dashboardWorkspace, scheduleWorkspace, scheduleScopedAppointments, patientWorkspace, clinicalWorkspace, crmWorkspace, formsWorkspace, journeyRecordsWorkspace, patientFilesWorkspace, pharmacyWorkspace, servicesWorkspace, staffDirectory, treatmentWorkspace, journeyReceipts, visibleInvoices, visiblePlans, journeyInvoiceIds, visibleClinicIds, patientScopedInvoices, patientScopedPatients, accountingWorkspace, reportsWorkspace, communityWorkspace, patientPortalWorkspace, staffPayrollWorkspace, inventoryWorkspace, learningWorkspace, settingsWorkspace } = model;
    const recordSection = {
        amountDueByPatient: patientWorkspace?.amountDueByPatient, available: patientWorkspace?.source === "database",
        clinics: visibleClinics, patientId: recordPatientId, patients: patientWorkspace?.patients ?? [], permittedViews,
    };
    const pharmacyPanel = <PharmacyPanel key={recordPatientId} patientWorkspace={patientWorkspace} pharmacyWorkspace={pharmacyWorkspace} recordPatientId={recordPatientId} visibleClinicIds={visibleClinicIds}/>;
    const formsPanel = <FormsPanel key={recordPatientId} formsWorkspace={formsWorkspace} patientWorkspace={patientWorkspace} recordPatientId={recordPatientId} visibleClinicIds={visibleClinicIds}/>;
    return (<LanguageContext.Provider value={{ language, t }}>
      <div className="app-shell">
      <AppSidebar activeView={recordPatientId ? "patients" : activeView} language={language} permittedViews={permittedViews}/>

      <main className="workspace">
        <AppTopbar assistant={session.role !== "PATIENT" && activeView !== "patient-app" &&
          <AiNativeAssistant key={[session.organizationId, session.userId, session.activeClinicId, activeView, language].join(":")}
            vi={language === "vi"} permittedViews={permittedViews} dashboardWorkspace={dashboardWorkspace}
            taskInboxWorkspace={taskInboxWorkspace} />} activeLanguage={language} alertsLabel="Alerts" allChainsLabel={t.allChains} chainOptions={chainOptions} chainScopeId={chainScopeId} chainScopeLabel={t.chainScope} currentPath={viewRoutes[activeView]} eyebrow={t.topbarEyebrow} inboxLabel={t.inbox} languageLabel={t.language} notificationWorkspace={taskInboxWorkspace} onChainScopeChange={(value) => {
            setChainScopeId(value);
            setPatientFilterId("all");
        }} onLanguageChange={setLanguage} organizationName={session.organizationName} roleLabel={t.roles[session.role]} signOutLabel={t.signOut} title={titleFor(activeView, language)} titleView={recordPatientId ? "patients" : undefined} userName={session.fullName}>
          {hasTopbarControls && (<div className="topbar-controls">
            {usesJourneyControls ? (<>
                <Button className="journey-patient-menu-trigger" aria-haspopup="dialog" aria-expanded={journeyPatientMenuOpen} onClick={() => setJourneyPatientMenuOpen(true)}>
                  <PanelRightOpen size={16} aria-hidden="true"/>
                  {journeyTopbarText[language].patientMenu}
                </Button>
                <PatientSearchCombobox query={journeyChartSearch} onQueryChange={(value) => {
                    setJourneyChartSearch(value);
                    setJourneySearchShowsSelectedPatientLabel(value.length > 0);
                }} matches={journeyPatientSearchMatches} selectedPatient={journeySelectedPatient ?? undefined} showSelectedPatientLabel={journeySearchShowsSelectedPatientLabel} placeholder={journeyTopbarText[language].searchPlaceholder} selectLabel={journeyTopbarText[language].selectPatient} noResultsLabel={language === "vi" ? "Không có bệnh nhân phù hợp" : "No matching patients"} onSelect={selectJourneyPatient}/>
                {(journeyChartSearch ||
                    (journeySelectedPatient && journeySearchShowsSelectedPatientLabel)) && (<button className="chart-clear-search topbar-clear-search" type="button" onClick={() => {
                        setJourneyChartSearch("");
                        setJourneySearchShowsSelectedPatientLabel(false);
                    }}>
                    {journeyTopbarText[language].clearSearch}
                  </button>)}
                <JourneyPatientMenu appointments={visibleAppointments} billingWorkspace={billingWorkspace} clinics={visibleClinics} language={language} onClose={() => setJourneyPatientMenuOpen(false)} onOpenBilling={(patientId) => openPatientRoute("billing", patientId)} onOpenProfile={(patientId) => openPatientRoute("patients", patientId)} onSelect={(patient) => {
                    selectJourneyPatient(patient);
                    setJourneyPatientMenuOpen(false);
                }} open={journeyPatientMenuOpen} patients={visiblePatients} selectedPatientId={journeySelectedPatient?.id ?? ""}/>
              </>) : activeView === "billing" ? (<>
                <PatientSearchCombobox query={billingSearch} onQueryChange={(value) => {
                    setBillingSearch(value);
                    setPatientFilterId("all");
                }} matches={billingPatientSearchMatches} selectedPatient={billingSelectedPatient} placeholder={billingTopbarText[language].searchPlaceholder} selectLabel={t.selectPatient} noResultsLabel={language === "vi" ? "Không có bệnh nhân phù hợp" : "No matching patients"} onSelect={(patient) => {
                    setPatientFilterId(patient.id);
                    setBillingSearch("");
                }}/>
                {(billingSearch || patientFilterId !== "all") && (<button className="chart-clear-search topbar-clear-search" type="button" onClick={() => {
                        setBillingSearch("");
                        setPatientFilterId("all");
                    }}>
                    {billingTopbarText[language].clearSearch}
                  </button>)}
              </>) : (<>
                <PatientSearchCombobox query={patientLookupSearch} onQueryChange={(value) => {
                    setPatientLookupSearch(value);
                    setPatientFilterId("all");
                }} matches={patientLookupSearchMatches} selectedPatient={selectedSharedPatient} placeholder={t.patientSearchPlaceholder} selectLabel={t.selectPatient} noResultsLabel={language === "vi" ? "Không có bệnh nhân phù hợp" : "No matching patients"} onSelect={(patient) => {
                    setPatientLookupSearch("");
                    if (activeView !== "dashboard") setPatientFilterId(patient.id);
                    if (activeView !== "schedule") openPatientRoute("patients", patient.id);
                }}/>
                {(patientLookupSearch || patientFilterId !== "all") && (<button className="chart-clear-search topbar-clear-search" type="button" onClick={() => {
                        setPatientLookupSearch("");
                        setPatientFilterId("all");
                        if (activeView === "patients") openPatientRoute("patients", "");
                    }}>
                    {t.clearSearch}
                  </button>)}
              </>)}
          </div>)}
        </AppTopbar>
        {activeView === "dashboard" && (<Dashboard permittedViews={permittedViews} collection={collection} production={production} todayVisits={todayVisits} utilization={utilization} visibleClinics={visibleClinics} visibleAppointments={patientScopedAppointments} taskInboxWorkspace={taskInboxWorkspace} dashboardWorkspace={dashboardWorkspace} scheduleWorkspace={scheduleWorkspace}/>)}
        {activeView === "schedule" && (<ScheduleBoard permittedViews={permittedViews} scheduleWorkspace={scheduleWorkspace} visibleAppointments={scheduleScopedAppointments} visibleClinics={visibleClinics}/>)}
        {activeView === "patients" && (<PatientsPanel permittedViews={permittedViews} patientWorkspace={patientWorkspace} role={session.role} text={workspaceText[language].patients} visibleClinics={visibleClinics} visiblePatients={visiblePatients}/>)}
        {(activeView === "journey" ||
            activeView === "clinical" ||
            activeView === "treatment") && (<PatientJourneyPanel permittedViews={permittedViews} actorName={session.fullName} billingWorkspace={billingWorkspace} clinicalWorkspace={clinicalWorkspace} crmWorkspace={crmWorkspace} formsWorkspace={formsWorkspace} journeyRecordsWorkspace={journeyRecordsWorkspace} patientFilesWorkspace={patientFilesWorkspace} patientWorkspace={patientWorkspace} pharmacyWorkspace={pharmacyWorkspace} scheduleWorkspace={scheduleWorkspace} servicesWorkspace={servicesWorkspace} staffDirectory={staffDirectory} session={session} treatmentWorkspace={treatmentWorkspace} chartSearch={journeyChartSearch} journeyReceipts={journeyReceipts} selectedPatientId={journeyRecordPatientId} visibleAppointments={visibleAppointments} visibleClinics={visibleClinics} visibleInvoices={visibleInvoices} visiblePatients={visiblePatients} visiblePlans={visiblePlans}/>)}
        {activeView === "billing" && (<BillingPanel permittedViews={permittedViews} actorName={session.fullName} billingSearch={billingSearch} billingWorkspace={billingWorkspace} journeyInvoiceIds={journeyInvoiceIds} journeyReceipts={journeyReceipts} visibleClinicIds={visibleClinicIds} visibleAppointments={visibleAppointments} visibleClinics={visibleClinics} visibleInvoices={patientScopedInvoices} visiblePatients={patientScopedPatients}/>)}
        {activeView === "accounting" && (<AccountingPanel accountingWorkspace={accountingWorkspace} visibleClinics={visibleClinics}/>)}
        {activeView === "crm" && (<CrmPanel crmWorkspace={crmWorkspace} patientWorkspace={patientWorkspace} visibleClinicIds={visibleClinicIds}/>)}
        {activeView === "reports" && (<ReportsPanel reportsWorkspace={reportsWorkspace} visibleClinicIds={visibleClinicIds} visibleClinics={visibleClinics}/>)}
        {activeView === "community" && (<CommunityPanel communityWorkspace={communityWorkspace} visibleClinicIds={visibleClinicIds}/>)}
        {activeView === "patient-app" && (<PatientAppPanel patientPortalWorkspace={patientPortalWorkspace}/>)}
        {activeView === "employee-app" && (<EmployeeAppPanel session={session} staffPayrollWorkspace={staffPayrollWorkspace} visibleClinics={visibleClinics}/>)}
        {activeView === "services" && (<ServicesPanel servicesWorkspace={servicesWorkspace}/>)}
        {activeView === "pharmacy" && (recordPatientId ? <PatientRecordSection {...recordSection} active="pharmacy">{pharmacyPanel}</PatientRecordSection> : pharmacyPanel)}
        {activeView === "forms" && (recordPatientId ? <PatientRecordSection {...recordSection} active="forms">{formsPanel}</PatientRecordSection> : formsPanel)}
        {activeView === "inventory" && (<InventoryPanel inventoryWorkspace={inventoryWorkspace} visibleClinics={visibleClinics}/>)}
        {activeView === "learning" && (<LearningPanel learningWorkspace={learningWorkspace} session={session} visibleClinics={visibleClinics}/>)}
        {activeView === "staff" && (<StaffPayrollPanel settingsWorkspace={settingsWorkspace} staffPayrollWorkspace={staffPayrollWorkspace} visibleClinics={visibleClinics}/>)}
        {activeView === "settings" && (<SettingsPanel settingsWorkspace={settingsWorkspace} clinicCount={visibleClinics.length} role={t.roles[session.role]}/>)}
      </main>
      </div>
    </LanguageContext.Provider>);
}
