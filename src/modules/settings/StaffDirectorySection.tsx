"use client";

import { UsersRound } from "lucide-react";
import type { AppRole } from "@/lib/permissions";
import type { StaffMember } from "@/lib/settings-types";
import { Button, DataTable, FilterBar, PanelHeader, type DataColumn } from "@/shared/ui";
import type { SettingsPanelModel } from "./settings-model";
import { roleText, StatusPill } from "./settings-shared";

type Props = Pick<SettingsPanelModel, "accountLabels" | "filteredStaff" | "language" | "roleOptions" | "setSelectedStaffId" | "setSettingsModal" | "setStaffConfigTab" | "setStaffRoleFilter" | "setStaffSearch" | "staff" | "staffRoleFilter" | "staffSearch" | "text">;

/** One row per account; everything editable opens in the account dialog. */
export function StaffDirectorySection({ accountLabels, filteredStaff, language, roleOptions, setSelectedStaffId, setSettingsModal, setStaffConfigTab, setStaffRoleFilter, setStaffSearch, staff, staffRoleFilter, staffSearch, text }: Props) {
  const roleRank = new Map(roleOptions.map(([role], index) => [role, index]));
  const rows = [...filteredStaff].sort((left, right) => (roleRank.get(left.role) ?? 99) - (roleRank.get(right.role) ?? 99) || left.fullName.localeCompare(right.fullName, language));
  const configure = (member: StaffMember) => {
    setSelectedStaffId(member.id);
    setStaffConfigTab(member.role === "PATIENT" ? "security" : "profile");
    setSettingsModal("staff-config");
  };
  const roles = (member: StaffMember) => {
    const active = member.roleAssignments.filter((assignment) => assignment.active);
    if (member.role === "PATIENT" || active.length === 0) return [roleText[language][member.role]];
    return active.map((assignment) => `${roleText[language][assignment.role]} · ${assignment.scope === "GLOBAL" ? accountLabels.globalScope : assignment.clinicName ?? text.clinic}`);
  };
  const columns: Array<DataColumn<StaffMember>> = [
    { key: "name", header: text.fullName, cell: (member) => (
      <span className="cell-stack">
        <strong>{member.fullName}</strong>
        <small>{member.email}</small>
        {member.employeeCode ? <small>{[member.employeeCode, member.title].filter(Boolean).join(" · ")}</small> : null}
      </span>
    ) },
    { key: "role", header: text.role, cell: (member) => <span className="cell-stack">{roles(member).map((role) => <span key={role}>{role}</span>)}</span> },
    { key: "clinics", header: text.clinic, cell: (member) => member.clinics.map((clinic) => clinic.name).join(", ") || text.noClinic },
    { key: "login", header: accountLabels.lastLogin, cell: (member) => member.lastLoginAt ?? "-" },
    { key: "status", header: language === "vi" ? "Trạng thái" : "Status", cell: (member) => (
      <span className="cell-stack">
        <StatusPill status={member.active ? "Active" : "Inactive"} />
        {member.mustChangePassword || member.hasPendingPasswordSetup ? <small>{accountLabels.passwordPending}</small> : null}
      </span>
    ) },
    { key: "configure", header: "", align: "end", cell: (member) => (
      <Button compact onClick={() => configure(member)}>
        {accountLabels.configureStaff}<span className="visually-hidden"> {member.fullName}</span>
      </Button>
    ) },
  ];

  return (
    <section className="panel settings-staff-panel" data-settings-block="accounts">
      <PanelHeader icon={UsersRound} title={accountLabels.staffDirectory} action={rows.length === staff.length ? `${staff.length}` : `${rows.length}/${staff.length}`} />
      <FilterBar
        activeCount={staffRoleFilter === "all" ? 0 : 1}
        label={language === "vi" ? "Bộ lọc" : "Filters"}
        leading={<input aria-label={accountLabels.staffSearch} onChange={(event) => setStaffSearch(event.target.value)} placeholder={accountLabels.staffSearchPlaceholder} type="search" value={staffSearch} />}
      >
        <label>
          <span>{text.role}</span>
          <select value={staffRoleFilter} onChange={(event) => setStaffRoleFilter(event.target.value as AppRole | "all")}>
            <option value="all">{accountLabels.staffFilterAllRoles}</option>
            {roleOptions.map(([value, label]) => <option key={value} value={value}>{label} ({staff.filter((member) => member.role === value).length})</option>)}
          </select>
        </label>
      </FilterBar>
      <DataTable caption={accountLabels.staffDirectory} columns={columns} empty={text.noStaff} language={language} pageSize={25} rowKey={(member) => member.id} rows={rows} />
    </section>
  );
}
