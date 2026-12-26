"use client";

import { X } from "lucide-react";
import { createServiceCatalogItemAction } from "@/app/(app)/services/actions";
import { MoneyInput } from "@/components/MoneyInput";
import { Button, IconButton, OperationalDialog } from "@/shared/ui";
import type { ServicesModel } from "./services-model";

type Props = Pick<ServicesModel, "canMutate" | "categories" | "labels" | "language" | "policies" | "serviceModal" | "setServiceModal">;

export function ServiceCreateDialog({ canMutate, categories, labels, language, policies, serviceModal, setServiceModal }: Props) {
  return (
    <>
      {serviceModal === "service" && (
        <OperationalDialog label={labels.addService} onClose={() => setServiceModal(null)}>
          <form
            action={createServiceCatalogItemAction}
            className="progress-modal service-modal"
            onClick={(event) => event.stopPropagation()}
            onSubmit={() => setServiceModal(null)}
          >
            <div className="progress-modal-header">
              <div>
                <span>{labels.catalog}</span>
                <h3>{labels.addService}</h3>
              </div>
              <IconButton
                onClick={() => setServiceModal(null)}
                label={labels.close}
              >
                <X size={18} />
              </IconButton>
            </div>
            <div className="progress-modal-grid service-modal-grid">
              <label>
                {labels.code}
                <input name="code" placeholder="LCR" disabled={!canMutate} required />
              </label>
              <label>
                {labels.name}
                <input name="name" disabled={!canMutate} required />
              </label>
              <label>
                {labels.nameEn}
                <input name="nameEn" disabled={!canMutate} />
              </label>
              <label>
                {labels.category}
                <select name="categoryId" disabled={!canMutate || categories.length === 0}>
                  {categories.map((category) => (
                    <option value={category.id} key={category.id}>
                      {language === "en" ? category.nameEn ?? category.name : category.name}
                    </option>
                  ))}
                </select>
              </label>
              <label>
                {labels.defaultPrice}
                <MoneyInput name="defaultPrice" placeholder="1.800.000" disabled={!canMutate} required />
              </label>
              <label>
                {labels.duration}
                <input name="defaultDurationMinutes" inputMode="numeric" disabled={!canMutate} />
              </label>
              <label>
                {labels.policy}
                <select name="defaultCompensationRuleId" disabled={!canMutate}>
                  <option value="">{language === "vi" ? "Mặc định" : "Default"}</option>
                  {policies.map((policy) => (
                    <option value={policy.id} key={policy.id}>
                      {policy.code} - {policy.name}
                    </option>
                  ))}
                </select>
              </label>
            </div>
            <div className="progress-modal-actions">
              <Button
                onClick={() => setServiceModal(null)}
              >
                {labels.cancel}
              </Button>
              <Button
                variant="primary"
                type="submit"
                disabled={!canMutate || categories.length === 0}
              >
                {labels.addService}
              </Button>
            </div>
          </form>
        </OperationalDialog>
      )}
    </>
  );
}
