"use client";

import { X } from "lucide-react";
import { createCompensationPolicyAction } from "@/app/(app)/services/actions";
import { Button, IconButton, OperationalDialog } from "@/shared/ui";
import { defaultServicePolicyDraftShares } from "./services-shared";
import type { ServicesModel } from "./services-model";

type Props = Pick<ServicesModel, "canMutate" | "labels" | "policyDraftWarning" | "serviceModal" | "setServiceModal" | "updatePolicyDraftShare">;

export function CompensationPolicyDialog({ canMutate, labels, policyDraftWarning, serviceModal, setServiceModal, updatePolicyDraftShare }: Props) {
  return (
    <>
      {serviceModal === "policy" && (
        <OperationalDialog label={labels.addPolicy} onClose={() => setServiceModal(null)}>
          <form
            action={createCompensationPolicyAction}
            className="progress-modal service-modal"
            onClick={(event) => event.stopPropagation()}
            onSubmit={() => setServiceModal(null)}
          >
            <div className="progress-modal-header">
              <div>
                <span>{labels.policy}</span>
                <h3>{labels.addPolicy}</h3>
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
                {labels.policyCode}
                <input name="code" placeholder="POLICY2" disabled={!canMutate} required />
              </label>
              <label>
                {labels.policyName}
                <input name="name" disabled={!canMutate} required />
              </label>
              <label>
                {labels.version}
                <input name="version" defaultValue="1" disabled={!canMutate} />
              </label>
              <label>
                {labels.doctorPool}
                <input name="doctorPoolPercent" inputMode="decimal" defaultValue="10" disabled={!canMutate} />
              </label>
              <label>
                {labels.assistantPool}
                <input name="assistantPoolPercent" inputMode="decimal" defaultValue="2" disabled={!canMutate} />
              </label>
              <label>
                {labels.consultant}
                <input
                  name="consultantSharePercent"
                  inputMode="decimal"
                  defaultValue={String(defaultServicePolicyDraftShares.consultant)}
                  onChange={updatePolicyDraftShare("consultant")}
                  disabled={!canMutate}
                />
              </label>
              <label>
                {labels.operator}
                <input
                  name="operatorSharePercent"
                  inputMode="decimal"
                  defaultValue={String(defaultServicePolicyDraftShares.operator)}
                  onChange={updatePolicyDraftShare("operator")}
                  disabled={!canMutate}
                />
              </label>
              <label>
                {labels.clinicalSupport}
                <input
                  name="clinicalSupportSharePercent"
                  inputMode="decimal"
                  defaultValue={String(defaultServicePolicyDraftShares.clinicalSupport)}
                  onChange={updatePolicyDraftShare("clinicalSupport")}
                  disabled={!canMutate}
                />
              </label>
              <label>
                {labels.assistantPrimary}
                <input
                  name="assistantPrimarySharePercent"
                  inputMode="decimal"
                  defaultValue={String(defaultServicePolicyDraftShares.assistantPrimary)}
                  onChange={updatePolicyDraftShare("assistantPrimary")}
                  disabled={!canMutate}
                />
              </label>
              <label>
                {labels.assistantSecondary}
                <input
                  name="assistantSecondarySharePercent"
                  inputMode="decimal"
                  defaultValue={String(defaultServicePolicyDraftShares.assistantSecondary)}
                  onChange={updatePolicyDraftShare("assistantSecondary")}
                  disabled={!canMutate}
                />
              </label>
            </div>
            {policyDraftWarning && (
              <div className="schedule-alert action service-policy-warning">
                <strong>{labels.warning}</strong>
                <span>{policyDraftWarning}</span>
              </div>
            )}
            <div className="progress-modal-actions">
              <Button
                onClick={() => setServiceModal(null)}
              >
                {labels.cancel}
              </Button>
              <Button variant="primary" type="submit" disabled={!canMutate || Boolean(policyDraftWarning)}>
                {labels.addPolicy}
              </Button>
            </div>
          </form>
        </OperationalDialog>
      )}
    </>
  );
}
