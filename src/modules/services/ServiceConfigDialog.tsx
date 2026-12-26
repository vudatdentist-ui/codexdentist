"use client";

import { Trash2, X } from "lucide-react";
import { addServiceMaterialAction, addServiceStepAction, deleteServiceCatalogItemAction, updateServiceCatalogItemAction, updateServiceStepAction } from "@/app/(app)/services/actions";
import { MoneyInput } from "@/components/MoneyInput";
import { Button, IconButton, OperationalDialog, WorkspaceTabs } from "@/shared/ui";
import { displayStatus } from "./services-shared";
import type { ServicesModel } from "./services-model";

type Props = Pick<ServicesModel, "canDeleteServices" | "canMutate" | "editingService" | "inventoryItems" | "labels" | "language" | "policies" | "serviceConfigTab" | "setEditingServiceId" | "setServiceConfigTab">;

export function ServiceConfigDialog({ canDeleteServices, canMutate, editingService, inventoryItems, labels, language, policies, serviceConfigTab, setEditingServiceId, setServiceConfigTab }: Props) {
  return (
    <>
      {editingService && (
        <OperationalDialog label={editingService.name} onClose={() => setEditingServiceId("")}>
          <div
            className="progress-modal service-modal service-config-modal"
            onClick={(event) => event.stopPropagation()}
          >
            <div className="progress-modal-header">
              <div>
                <span>{editingService.code}</span>
                <h3>{editingService.name}</h3>
              </div>
              <IconButton
                small
                onClick={() => setEditingServiceId("")}
                label={labels.close}
              >
                <X size={16} />
              </IconButton>
            </div>

            <WorkspaceTabs className="service-config-tabs" role="tablist" aria-label={labels.configure}>
              <button
                className={serviceConfigTab === "details" ? "active" : ""}
                type="button"
                role="tab"
                aria-selected={serviceConfigTab === "details"}
                onClick={() => setServiceConfigTab("details")}
              >
                {labels.details}
              </button>
              <button
                className={serviceConfigTab === "steps" ? "active" : ""}
                type="button"
                role="tab"
                aria-selected={serviceConfigTab === "steps"}
                onClick={() => setServiceConfigTab("steps")}
              >
                {labels.steps}
              </button>
              <button
                className={serviceConfigTab === "materials" ? "active" : ""}
                type="button"
                role="tab"
                aria-selected={serviceConfigTab === "materials"}
                onClick={() => setServiceConfigTab("materials")}
              >
                {labels.material}
              </button>
            </WorkspaceTabs>

            {serviceConfigTab === "details" && (
            <>
              <form action={updateServiceCatalogItemAction} className="service-edit-form">
                <input name="serviceId" type="hidden" value={editingService.id} />
                <label>
                  {labels.name}
                  <input name="name" defaultValue={editingService.name} disabled={!canMutate} />
                </label>
                <label>
                  {labels.nameEn}
                  <input
                    name="nameEn"
                    defaultValue={editingService.nameEn ?? ""}
                    disabled={!canMutate}
                  />
                </label>
                <label>
                  {labels.defaultPrice}
                  <MoneyInput
                    name="defaultPrice"
                    defaultValue={String(editingService.defaultPrice)}
                    disabled={!canMutate}
                  />
                </label>
                <label>
                  {labels.duration}
                  <input
                    name="defaultDurationMinutes"
                    inputMode="numeric"
                    defaultValue={editingService.defaultDurationMinutes ?? ""}
                    disabled={!canMutate}
                  />
                </label>
                <label>
                  {labels.policy}
                  <select
                    name="defaultCompensationRuleId"
                    defaultValue={editingService.defaultCompensationRuleId ?? ""}
                    disabled={!canMutate}
                  >
                    <option value="">{language === "vi" ? "Mặc định" : "Default"}</option>
                    {policies.map((policy) => (
                      <option value={policy.id} key={policy.id}>
                        {policy.code} - {policy.name}
                      </option>
                    ))}
                  </select>
                </label>
                <label>
                  {labels.status}
                  <select name="status" defaultValue={editingService.status} disabled={!canMutate}>
                    <option value="DRAFT">{displayStatus("DRAFT", language)}</option>
                    <option value="ACTIVE">{displayStatus("ACTIVE", language)}</option>
                    <option value="RETIRED" disabled={!canDeleteServices && editingService.status !== "RETIRED"}>
                      {displayStatus("RETIRED", language)}
                    </option>
                  </select>
                </label>
                <button type="submit" disabled={!canMutate}>
                  {labels.save}
                </button>
              </form>
              {canDeleteServices && (
                <form
                  action={deleteServiceCatalogItemAction}
                  className="service-danger-form"
                  onSubmit={(event) => {
                    if (!window.confirm(labels.deleteServiceConfirm)) {
                      event.preventDefault();
                    }
                  }}
                >
                  <input name="serviceId" type="hidden" value={editingService.id} />
                  <Button variant="danger" type="submit">
                    <Trash2 size={16} />
                    {labels.deleteService}
                  </Button>
                </form>
              )}
            </>
            )}

            {serviceConfigTab === "steps" && (
            <>
            <div className="service-step-edit-list">
              {editingService.steps.map((step) => (
                <form
                  action={updateServiceStepAction}
                  className="service-step-edit-form"
                  key={step.id}
                >
                  <input name="stepId" type="hidden" value={step.id} />
                  <span>{step.sequence}</span>
                  <input
                    aria-label={labels.stepName}
                    name="name"
                    defaultValue={step.name}
                    disabled={!canMutate}
                    required
                  />
                  <input
                    aria-label={labels.stepDescription}
                    name="description"
                    defaultValue={step.description ?? ""}
                    placeholder={labels.stepDescription}
                    disabled={!canMutate}
                  />
                  <input
                    aria-label={labels.stepProgress}
                    name="defaultProgress"
                    inputMode="numeric"
                    defaultValue={step.defaultProgress ?? ""}
                    disabled={!canMutate}
                  />
                  <input
                    aria-label={labels.duration}
                    name="expectedMinutes"
                    inputMode="numeric"
                    defaultValue={step.expectedMinutes ?? ""}
                    disabled={!canMutate}
                  />
                  <button type="submit" disabled={!canMutate}>
                    {labels.save}
                  </button>
                </form>
              ))}
            </div>

            <form action={addServiceStepAction} className="service-step-form">
              <input name="serviceId" type="hidden" value={editingService.id} />
              <input
                name="name"
                placeholder={labels.stepName}
                disabled={!canMutate}
                required
              />
              <input
                name="description"
                placeholder={labels.stepDescription}
                disabled={!canMutate}
              />
              <input
                name="defaultProgress"
                inputMode="numeric"
                placeholder={labels.stepProgress}
                disabled={!canMutate}
              />
              <input
                name="expectedMinutes"
                inputMode="numeric"
                placeholder={labels.duration}
                disabled={!canMutate}
              />
              <button type="submit" disabled={!canMutate}>
                {labels.addStep}
              </button>
            </form>
            </>
            )}

            {serviceConfigTab === "materials" && (
            <>
            <div className="service-steps">
              {editingService.materials.length > 0 ? (
                editingService.materials.map((material) => (
                  <span key={material.id}>
                    {material.itemCode ?? material.name}: {material.quantity ?? 0}{" "}
                    {material.unit ?? ""}
                  </span>
                ))
              ) : (
                <span>{labels.noMaterials}</span>
              )}
            </div>

            <form action={addServiceMaterialAction} className="service-step-form">
              <input name="serviceId" type="hidden" value={editingService.id} />
              <select name="inventoryItemId" disabled={!canMutate}>
                <option value="">{labels.inventoryItem}</option>
                {inventoryItems.map((item) => (
                  <option value={item.id} key={item.id}>
                    {item.code} - {item.name} ({item.onHandQuantity} {item.unit})
                  </option>
                ))}
              </select>
              <input
                name="name"
                placeholder={labels.materialName}
                disabled={!canMutate}
                required
              />
              <input
                name="quantity"
                inputMode="decimal"
                placeholder={labels.materialQuantity}
                disabled={!canMutate}
                required
              />
              <input name="unit" placeholder={labels.materialUnit} disabled={!canMutate} />
              <label className="inline-checkbox">
                <input name="required" type="checkbox" disabled={!canMutate} />
                {labels.requiredMaterial}
              </label>
              <button type="submit" disabled={!canMutate}>
                {labels.addMaterial}
              </button>
            </form>
            </>
            )}
          </div>
        </OperationalDialog>
      )}
    </>
  );
}
