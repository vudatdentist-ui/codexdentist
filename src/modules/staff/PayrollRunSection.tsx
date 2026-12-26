"use client";

import { Building2, WalletCards } from "lucide-react";
import Link from "next/link";
import { createPayrollRunFromAccrualsAction, importPayrollPoliciesAction, updatePayrollPolicyAction } from "@/app/(app)/staff/actions";
import { MoneyInput } from "@/components/MoneyInput";
import { formatVnd } from "@/lib/data";
import { Button, DataTable, MetricCard, PanelHeader } from "@/shared/ui";
import { uiText } from "./staff-payroll-shared";
import type { StaffPayrollModel } from "./staff-payroll-model";

type Props = Pick<StaffPayrollModel, "activeStaff" | "activeStaffSection" | "canManageAllClinics" | "canMutate" | "earnedAccruals" | "formClinics" | "hrLabels" | "labels" | "language" | "monthStart" | "payrollPolicyDefaults" | "payrollRuns" | "payrollScope" | "selectedPayrollPolicy" | "settingsWorkspace" | "staffClinicFilter" | "today" | "totalAccrual">;

export function PayrollRunSection({ activeStaff, activeStaffSection, canManageAllClinics, canMutate, earnedAccruals, formClinics, hrLabels, labels, language, monthStart, payrollPolicyDefaults, payrollRuns, payrollScope, selectedPayrollPolicy, settingsWorkspace, staffClinicFilter, today, totalAccrual }: Props) {
  return (
    <>
      {activeStaffSection === "payroll" ? (
        <>
      <div className="metric-grid">
        <MetricCard label={labels.staff} value={String(activeStaff.length)} tone="blue" />
        <MetricCard label={labels.earned} value={String(earnedAccruals.length)} tone="teal" />
        <MetricCard
          label={labels.totalAccrual}
          value={formatVnd(totalAccrual)}
          tone="green"
        />
        <MetricCard label={labels.payrollRuns} value={String(payrollRuns.length)} tone="violet" />
      </div>
        </>
      ) : null}

      {activeStaffSection === "overview" || activeStaffSection === "payroll" ? (
      <section className="content-grid service-management-grid">
        {activeStaffSection === "overview" ? (
        <section className="panel">
          <PanelHeader icon={Building2} title={labels.staff} action={`${activeStaff.length}`} />
          <DataTable
            caption={labels.staff}
            columns={[
              { key: "name", header: labels.staff, cell: (member) => <span className="cell-stack"><strong>{member.fullName}</strong><small>{member.employeeCode}</small></span> },
              { key: "role", header: language === "vi" ? "Vai trò" : "Role", cell: (member) => uiText[language].roles[member.role] },
              { key: "clinic", header: uiText[language].clinicScope, cell: (member) => member.clinicName ?? settingsWorkspace?.clinics[0]?.name ?? "-" },
            ]}
            empty={language === "vi" ? "Không có nhân sự đang hoạt động" : "No active staff"}
            language={language}
            pageSize={25}
            rowKey={(member) => member.id}
            rows={activeStaff}
          />
        </section>
        ) : null}

        {activeStaffSection === "payroll" ? (
        <section className="panel">
          <PanelHeader icon={WalletCards} title={labels.createRun} action={labels.draft} />
          <details className="staff-workflow-details">
            <summary>{hrLabels.payrollPolicyWorkflow}</summary>
          <form action={updatePayrollPolicyAction} className="staff-form" key={`policy-${payrollScope}`}>
            <input name="clinicId" type="hidden" value={payrollScope} />
            <div className="settings-archive-note">
              {labels.currentPayrollPolicy}:{" "}
              {selectedPayrollPolicy?.name ?? labels.defaultRule}
            </div>
            <label className="form-check-row">
              <input
                name="includeBaseSalary"
                type="checkbox"
                defaultChecked={payrollPolicyDefaults.includeBaseSalary}
                disabled={!canMutate}
              />
              {labels.includeBaseSalary}
            </label>
            <label>
              {labels.standardWorkdays}
              <input
                name="standardWorkdays"
                inputMode="numeric"
                defaultValue={payrollPolicyDefaults.standardWorkdays}
                disabled={!canMutate}
              />
            </label>
            <label>
              {labels.taxPercent}
              <input
                name="taxPercent"
                inputMode="decimal"
                defaultValue={payrollPolicyDefaults.taxPercent}
                disabled={!canMutate}
              />
            </label>
            <label>
              {labels.insurancePercent}
              <input
                name="insurancePercent"
                inputMode="decimal"
                defaultValue={payrollPolicyDefaults.insurancePercent}
                disabled={!canMutate}
              />
            </label>
            <label>
              {labels.otherDeduction}
              <MoneyInput
                name="otherDeductionAmount"
                defaultValue={payrollPolicyDefaults.otherDeductionAmount}
                disabled={!canMutate}
              />
            </label>
            <label>
              {labels.roleOverrides}
              <textarea
                name="roleOverridesJson"
                defaultValue={payrollPolicyDefaults.roleOverridesJson}
                placeholder={labels.overridePlaceholder}
                rows={3}
                disabled={!canMutate}
              />
            </label>
            <label>
              {labels.staffOverrides}
              <textarea
                name="staffOverridesJson"
                defaultValue={payrollPolicyDefaults.staffOverridesJson}
                placeholder='{"NV000001":{"otherDeductionAmount":200000}}'
                rows={3}
                disabled={!canMutate}
              />
            </label>
            <button type="submit" disabled={!canMutate}>
              {labels.savePayrollPolicy}
            </button>
          </form>
          </details>
          <details className="staff-workflow-details">
            <summary>{hrLabels.payrollImportWorkflow}</summary>
          <div className="service-action-row">
            <Link className="secondary-button" href="/staff/payroll-policy-export">
              {labels.exportPolicies}
            </Link>
          </div>
          <form action={importPayrollPoliciesAction} className="staff-form">
            <label>
              {labels.importPolicies}
              <textarea
                name="csvText"
                placeholder={labels.importPolicyPlaceholder}
                rows={4}
                disabled={!canMutate}
              />
            </label>
            <button type="submit" disabled={!canMutate}>
              {labels.importPolicies}
            </button>
          </form>
          </details>
          <details className="staff-workflow-details">
            <summary>{hrLabels.payrollRunWorkflow}</summary>
          <form
            action={createPayrollRunFromAccrualsAction}
            className="staff-form"
            key={`run-${staffClinicFilter}`}
            onSubmit={(event) => {
              if (!window.confirm(labels.confirmCreateRun)) {
                event.preventDefault();
              }
            }}
          >
            <label>
              {labels.periodStart}
              <input
                name="periodStart"
                type="date"
                defaultValue={monthStart}
                disabled={!canMutate}
                required
              />
            </label>
            <label>
              {labels.periodEnd}
              <input
                name="periodEnd"
                type="date"
                defaultValue={today}
                disabled={!canMutate}
                required
              />
            </label>
            <label>
              {uiText[language].clinicScope}
              <select name="clinicId" disabled={!canMutate}>
                {canManageAllClinics && <option value="all">{uiText[language].allClinics}</option>}
                {formClinics.map((clinic) => (
                  <option value={clinic.id} key={clinic.id}>
                    {clinic.name}
                  </option>
                ))}
              </select>
            </label>
            <label className="form-check-row">
              <input
                name="includeBaseSalary"
                type="checkbox"
                defaultChecked={payrollPolicyDefaults.includeBaseSalary}
                disabled={!canMutate}
              />
              {labels.includeBaseSalary}
            </label>
            <label>
              {labels.standardWorkdays}
              <input
                name="standardWorkdays"
                inputMode="numeric"
                defaultValue={payrollPolicyDefaults.standardWorkdays}
                disabled={!canMutate}
              />
            </label>
            <label>
              {labels.taxPercent}
              <input
                name="taxPercent"
                inputMode="decimal"
                defaultValue={payrollPolicyDefaults.taxPercent}
                disabled={!canMutate}
              />
            </label>
            <label>
              {labels.insurancePercent}
              <input
                name="insurancePercent"
                inputMode="decimal"
                defaultValue={payrollPolicyDefaults.insurancePercent}
                disabled={!canMutate}
              />
            </label>
            <label>
              {labels.otherDeduction}
              <MoneyInput
                name="otherDeductionAmount"
                defaultValue={payrollPolicyDefaults.otherDeductionAmount}
                disabled={!canMutate}
              />
            </label>
            <Button variant="primary" type="submit" disabled={!canMutate}>
              <WalletCards size={16} />
              {labels.createRun}
            </Button>
          </form>
          </details>
        </section>
        ) : null}
      </section>
      ) : null}
    </>
  );
}
