import { Search, X } from "lucide-react";
import { useAppLanguage } from "@/components/AppLanguage";
import type { Patient } from "@/lib/data";
import { patientCodeFor } from "@/lib/patient-presentation";
import { normalizeSearchText } from "@/shared/search";

export type PatientSearchRecord = Pick<Patient, "id" | "name" | "phone"> & Partial<Pick<Patient, "address" | "age" | "city" | "consent" | "email" | "flags" | "gender" | "guardianName" | "leadSource" | "nationalId" | "patientCode" | "visitReason">>;

function patientSearchDisplayLabel(patient: PatientSearchRecord) {
  return `${patientCodeFor(patient)} - ${patient.name} - ${patient.phone}`;
}

/** Finds the patient a visit is booked for. */
export function PatientSearchCombobox({
  disabled = false,
  hideIcon = false,
  matches,
  noResultsLabel,
  onQueryChange,
  onSelect,
  placeholder,
  query,
  selectedPatient,
  selectLabel,
}: {
  disabled?: boolean;
  hideIcon?: boolean;
  matches: PatientSearchRecord[];
  noResultsLabel: string;
  onQueryChange: (value: string) => void;
  onSelect: (patient: PatientSearchRecord) => void;
  placeholder: string;
  query: string;
  selectedPatient?: PatientSearchRecord | null;
  selectLabel: string;
}) {
  const { language } = useAppLanguage();
  const showDropdown = !disabled && query.trim().length > 0 && !selectedPatient;
  return (
    <div className="patient-search-combobox">
      {!hideIcon ? <Search size={15} aria-hidden="true" /> : null}
      <input
        aria-label={selectLabel}
        disabled={disabled}
        onChange={(event) => onQueryChange(event.target.value)}
        placeholder={placeholder}
        type="search"
        value={selectedPatient ? patientSearchDisplayLabel(selectedPatient) : query}
      />
      {selectedPatient && !disabled ? (
        <button aria-label={language === "vi" ? "Xóa tìm kiếm bệnh nhân" : "Clear patient search"} type="button" onClick={() => onQueryChange("")}>
          <X size={14} />
        </button>
      ) : null}
      {showDropdown ? (
        <div className="patient-search-dropdown" role="listbox">
          {matches.length > 0 ? (
            matches.slice(0, 8).map((patient) => (
              <button key={patient.id} type="button" role="option" onMouseDown={(event) => event.preventDefault()} onClick={() => onSelect(patient)}>
                <strong>{patientSearchDisplayLabel(patient)}</strong>
                <span>{[patient.email, patient.address, patient.city].filter(Boolean).join(" \u00b7 ")}</span>
              </button>
            ))
          ) : (
            <div className="patient-search-empty">{noResultsLabel}</div>
          )}
        </div>
      ) : null}
    </div>
  );
}

export function patientMatchesExactSelectorSearch(patient: PatientSearchRecord, query: string) {
  if (!query) return true;
  return [patientCodeFor(patient), patient.name, patient.phone, patient.email, patient.nationalId, patient.address, patient.city]
    .filter(Boolean)
    .some((value) => normalizeSearchText(value).includes(query));
}
