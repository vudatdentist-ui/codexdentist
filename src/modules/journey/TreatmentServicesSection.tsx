"use client";
import { Trash2, WalletCards } from "lucide-react";
import { deleteJourneyTreatmentServiceAction, updateJourneyTreatmentServiceDiscountAction } from "@/app/(app)/journey/actions";
import { MoneyInput } from "@/components/MoneyInput";
import { DataTable, IconButton, PanelHeader, type DataColumn } from "@/shared/ui";
import { formatVnd } from "@/lib/data";
import { displayStatus, serviceProgressOptions, serviceProgressIsCancelled, serviceProgressPercent, serviceProgressLabelFromPercent, serviceProgressPercentOptions, displayServiceInstanceCode, } from "./journey-shared";
import type { PatientJourneyPanelModel } from "./journey-model";
type TreatmentService = PatientJourneyPanelModel["filteredTreatmentServices"][number];

/** Money already moved for this service; its price may no longer change here. */
function hasPayments(service: TreatmentService) {
    return (service.invoicedAmount ?? 0) > 0 || (service.collectedAmount ?? 0) > 0 || (service.creditAllocatedAmount ?? 0) > 0;
}

export function TreatmentServicesSection(model: Pick<PatientJourneyPanelModel, "jt" | "canDeleteTreatmentServices" | "filteredTreatmentServices" | "serviceAppliedAmount" | "visiblePatientsById" | "setPendingProgressUpdate" | "updateServiceProgress" | "language" | "updateServiceDiscount" | "submitServiceDiscountOnBlur" | "selectedPatientKey" | "removeDraftTreatmentService" | "chartSearchQuery">) {
    const { jt, canDeleteTreatmentServices, filteredTreatmentServices, serviceAppliedAmount, visiblePatientsById, setPendingProgressUpdate, updateServiceProgress, language, updateServiceDiscount, submitServiceDiscountOnBlur, selectedPatientKey, removeDraftTreatmentService, chartSearchQuery } = model;
    const columns: Array<DataColumn<TreatmentService>> = [
        { key: "service", header: jt.services.serviceName, cell: (service) => (<span className="cell-stack">
            {service.serviceName}
            <small>{displayServiceInstanceCode(service, visiblePatientsById.get(service.patientId))}</small>
            {(service.createdBy || service.compensationRuleName) && (<small>
                {[service.createdBy && `${jt.services.createdBy} ${service.createdBy}`, service.compensationRuleName].filter(Boolean).join(" · ")}
              </small>)}
          </span>) },
        { key: "diagnosis", header: `${jt.services.object} / ${jt.services.diagnosis}`, cell: (service) => (<span className="cell-stack">{service.object}<small>{service.diagnosis}</small></span>) },
        { key: "progress", header: jt.services.progress, cell: (service) => {
            const percent = serviceProgressPercent(service.progress);
            return (<div className="service-progress-cell">
              {service.source === "database" ? (<select aria-label={jt.services.progress} value={String(percent)} onChange={(event) => {
                        const toProgressPercent = Number(event.target.value);
                        if (Number.isNaN(toProgressPercent) ||
                            toProgressPercent === percent) {
                            return;
                        }
                        setPendingProgressUpdate({
                            serviceId: service.id,
                            clinicId: service.clinicId ?? "",
                            consultantId: service.createdById ?? null,
                            serviceLabel: displayServiceInstanceCode(service, visiblePatientsById.get(service.patientId)),
                            serviceName: service.serviceName,
                            fromProgressPercent: percent,
                            toProgressPercent,
                            steps: service.progressSteps ?? [],
                        });
                    }}>
                            {serviceProgressPercentOptions(percent, service.progressSteps).map((step) => (<option value={step} key={step}>
                                {displayStatus(serviceProgressLabelFromPercent(step, undefined, service.progressSteps), language)}
                              </option>))}
                          </select>) : service.source === "odontogram" ? (<select aria-label={jt.services.progress} value={service.progress} onChange={(event) => updateServiceProgress(service.id, event.target.value)}>
                            {serviceProgressOptions.map((progress) => (<option value={progress} key={progress}>
                                {displayStatus(progress, language)}
                              </option>))}
                          </select>) : (<span>{displayStatus(service.progress, language)}</span>)}
              <div className={serviceProgressIsCancelled(service.progress)
                ? "journey-service-progress cancelled"
                : "journey-service-progress"} role="progressbar" aria-label={`${displayStatus(service.progress, language)} ${percent}%`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent}>
                <span className="journey-service-progress-track"><span className="journey-service-progress-fill" style={{ width: `${percent}%` }}/></span>
                <strong>{percent}%</strong>
              </div>
            </div>);
        } },
        { key: "discount", header: jt.services.discount, align: "end", cell: (service) => service.source === "odontogram" ? (
                          <MoneyInput name={`discount-${service.id}`} value={service.discount} onValueChange={(amount) => updateServiceDiscount(service.id, amount)}/>) : service.source === "database" && !hasPayments(service) ? (<form action={updateJourneyTreatmentServiceDiscountAction} className="journey-service-discount-form" onBlur={(event) => submitServiceDiscountOnBlur(event, service.discount)}>
                          <input name="patientId" type="hidden" value={selectedPatientKey}/>
                          <input name="treatmentServiceId" type="hidden" value={service.id}/>
                          <MoneyInput aria-label={jt.services.discount} name="discount" defaultValue={service.discount}/>
                        </form>) : (<span>{formatVnd(service.discount)}</span>) },
        { key: "price", header: jt.services.finalPrice, align: "end", cell: (service) => (<span className="cell-stack">{formatVnd(service.finalPrice)}{service.listPrice !== service.finalPrice && <small>{jt.services.listPrice} {formatVnd(service.listPrice)}</small>}</span>) },
        { key: "collected", header: jt.services.collected, align: "end", cell: (service) => <strong>{formatVnd(Math.min(serviceAppliedAmount(service.id), service.finalPrice))}</strong> },
    ];
    if (canDeleteTreatmentServices) columns.push({ key: "actions", header: "", align: "end", cell: (service) => {
        const serviceDeleteLocked = service.progress !== "Planned (0%)" || serviceProgressPercent(service.progress) > 0 ||
            (service.progressEvents?.length ?? 0) > 0 || hasPayments(service);
        return service.source === "database" ? (serviceDeleteLocked ? (<IconButton small disabled label={jt.services.deleteLocked}>
                                <Trash2 size={16}/>
                              </IconButton>) : (<form action={deleteJourneyTreatmentServiceAction} onSubmit={(event) => {
                            if (!window.confirm(jt.services.deleteConfirm)) {
                                event.preventDefault();
                            }
                        }}>
                                <input name="patientId" type="hidden" value={selectedPatientKey}/>
                                <input name="treatmentServiceId" type="hidden" value={service.id}/>
                                <IconButton small className="danger-icon" type="submit" label={jt.services.delete}>
                                  <Trash2 size={16}/>
                                </IconButton>
                              </form>)) : service.source === "odontogram" ? (<IconButton small className="danger-icon" onClick={() => {
                            if (window.confirm(jt.services.deleteConfirm)) {
                                removeDraftTreatmentService(service.id);
                            }
                        }} label={jt.services.delete}>
                              <Trash2 size={16}/>
                            </IconButton>) : null;
    } });
    return (<section className="panel journey-services-panel" id="chart-services">
            <PanelHeader icon={WalletCards} title={jt.services.title} action={String(filteredTreatmentServices.length)}/>
            <DataTable caption={jt.services.title} columns={columns} empty={chartSearchQuery ? jt.empty.noMatchingServices : jt.empty.noServices} language={language} rowKey={(service) => service.id} rows={filteredTreatmentServices}/>
          </section>);
}
