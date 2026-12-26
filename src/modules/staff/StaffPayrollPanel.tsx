"use client";

import { FilterBar, WorkspaceTabs } from "@/shared/ui";
import { StaffOverviewSection } from "./StaffOverviewSection";
import { PendingLeaveSection } from "./PendingLeaveSection";
import { StaffTimeSection } from "./StaffTimeSection";
import { PayrollHistorySection } from "./PayrollHistorySection";
import { PayrollRunSection } from "./PayrollRunSection";
import { uiText, workspaceMessageText } from "./staff-payroll-shared";
import { useStaffPayrollModel } from "./staff-payroll-model";

export function StaffPayrollPanel(props: Parameters<typeof useStaffPayrollModel>[0]) {
  const model = useStaffPayrollModel(props);
  const { activeStaffSection, hrLabels, labels, language, notice, setActiveStaffSection, setStaffClinicFilter, staffClinicFilter, staffPayrollWorkspace, visibleClinics } = model;

  return (
    <section className="view-stack">
      {(staffPayrollWorkspace?.message || notice) && (
        <div className={notice ? "schedule-alert action" : "schedule-alert"}>
          {notice ?? workspaceMessageText(staffPayrollWorkspace?.message, language)}
        </div>
      )}
      <FilterBar label={language === "vi" ? "Bộ lọc" : "Filters"}>
        <label>
          {hrLabels.clinicFilter}
          <select
            value={staffClinicFilter}
            onChange={(event) => setStaffClinicFilter(event.target.value)}
          >
            <option value="all">{uiText[language].allClinics}</option>
            {visibleClinics.map((clinic) => (
              <option value={clinic.id} key={clinic.id}>
                {clinic.name}
              </option>
            ))}
          </select>
        </label>
      </FilterBar>
      <WorkspaceTabs className="segmented staff-section-tabs" role="tablist" aria-label={labels.heading}>
        {[
          { key: "overview", label: labels.tabOverview },
          { key: "time", label: labels.tabTime },
          { key: "leave", label: labels.tabLeave },
          { key: "payroll", label: labels.tabPayroll },
        ].map((section) => (
          <button
            aria-selected={activeStaffSection === section.key}
            className={activeStaffSection === section.key ? "active" : ""}
            key={section.key}
            onClick={() =>
              setActiveStaffSection(
                section.key as "overview" | "time" | "leave" | "payroll",
              )
            }
            role="tab"
            type="button"
          >
            {section.label}
          </button>
        ))}
      </WorkspaceTabs>
      <StaffOverviewSection {...model} />
      <PendingLeaveSection {...model} />
      <PayrollRunSection {...model} />
      <StaffTimeSection {...model} />
      <PayrollHistorySection {...model} />
    </section>
  );
}
