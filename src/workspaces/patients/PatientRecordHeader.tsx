"use client";

import Link from "next/link";
import { useLayoutEffect, useRef, type MouseEvent, type ReactNode } from "react";
import { useAppLanguage } from "@/components/AppLanguage";
import { formatVnd, type Patient } from "@/lib/data";
import { patientCodeFor } from "@/lib/patient-presentation";
import { patientRecordTabs, type PatientRecordTab } from "./patient-record-tabs";

const labels = {
  vi: { age: "tuổi", alerts: "Lưu ý y khoa", back: "Danh sách", due: "Còn phải thu", noAlerts: "Chưa ghi nhận lưu ý y khoa", tabs: "Các phần của hồ sơ" },
  en: { age: "years", alerts: "Medical alerts", back: "All patients", due: "Amount due", noAlerts: "No medical alerts recorded", tabs: "Record sections" },
};

/**
 * One header for every screen of a patient's record: who this is, what to watch
 * for and what is owed stay in view while the tabs move between the sections.
 */
export function PatientRecordHeader({ active, amountDue, backLink, clinicName, counts, onLeave, onSelect, patient, permittedViews }: {
  active: PatientRecordTab;
  amountDue?: number;
  /** Replaces the link back to the patient list. */
  backLink?: ReactNode;
  clinicName?: string;
  counts?: Partial<Record<PatientRecordTab, number>>;
  /** Return false to stay, for example to keep an unsaved note. */
  onLeave?: () => boolean;
  /** Opens a section of the chart page in place. */
  onSelect?: (tab: PatientRecordTab) => void;
  patient: Patient;
  permittedViews: ReadonlySet<string>;
}) {
  const { language } = useAppLanguage();
  const text = labels[language];
  const alerts = patient.flags.filter((flag) => flag.trim().toLowerCase() !== "no medical alerts recorded");
  const tabs = useRef<HTMLElement>(null);
  // On a phone the row scrolls sideways; keep the open section's tab in view.
  useLayoutEffect(() => {
    const current = tabs.current?.querySelector<HTMLElement>("[aria-current]");
    if (tabs.current && current) tabs.current.scrollLeft = current.offsetLeft - (tabs.current.clientWidth - current.offsetWidth) / 2;
  }, [active]);
  const guard = (event: MouseEvent) => {
    if (onLeave && !onLeave()) event.preventDefault();
  };

  return (
    <div className="patient-record-header">
      <header className="patient-dossier-heading">
        <div className="patient-record-identity">
          <h2>{patient.name}</h2>
          <p>
            <span className="patient-record-number">{patientCodeFor(patient)}</span>
            {patient.age ? <span>{patient.age} {text.age}</span> : null}
            <span>{patient.phone}</span>
            {clinicName ? <span>{clinicName}</span> : null}
          </p>
        </div>
        {alerts.length > 0 ? (
          <ul className="patient-record-alerts" aria-label={text.alerts}>
            {alerts.map((alert) => <li key={alert}>{alert}</li>)}
          </ul>
        ) : <p className="patient-record-alerts is-empty">{text.noAlerts}</p>}
        {amountDue !== undefined ? (
          <p className="patient-record-due"><span>{text.due}</span><strong className={amountDue > 0 ? "is-owed" : undefined}>{formatVnd(amountDue)}</strong></p>
        ) : null}
        {backLink ?? (permittedViews.has("patients")
          ? <Link className="secondary-button patient-record-back" href="/patients" onClick={guard}>{text.back}</Link>
          : null)}
      </header>
      <nav className="record-section-nav" ref={tabs} aria-label={text.tabs}>
        {patientRecordTabs(patient.id, permittedViews, Boolean(onSelect)).map((tab) => {
          const content = <>{tab.label[language]}{counts?.[tab.id] ? <b>{counts[tab.id]}</b> : null}</>;
          const current = tab.id === active ? "page" as const : undefined;
          // Sections of the open chart switch in place so drafts stay on screen.
          return onSelect && tab.href.startsWith("#")
            ? <a aria-current={current} href={tab.href} key={tab.id} onClick={(event) => {
              if (event.metaKey || event.ctrlKey || event.shiftKey) return;
              event.preventDefault();
              onSelect(tab.id);
            }}>{content}</a>
            : <Link aria-current={current} href={tab.href} key={tab.id} onClick={guard}>{content}</Link>;
        })}
      </nav>
    </div>
  );
}
