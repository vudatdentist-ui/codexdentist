"use client";

import { Trash2, WalletCards } from "lucide-react";
import { deleteCompensationPolicyAction } from "@/app/(app)/services/actions";
import { EmptyState, IconButton, PanelHeader } from "@/shared/ui";
import { StatusPill, servicePolicyShareWarning } from "./services-shared";
import type { ServicesModel } from "./services-model";

type Props = Pick<ServicesModel, "canMutate" | "labels" | "language" | "policies" | "serviceSection">;

export function CompensationPolicySection({ canMutate, labels, language, policies, serviceSection }: Props) {
  return (
    <>
      {serviceSection === "compensation" && (
      <section className="panel">
        <PanelHeader icon={WalletCards} title={labels.policyList} action={`${policies.length}`} />
        <div className="service-catalog-list compact">
          {policies.length > 0 ? (
            policies.map((policy) => {
              const policyWarning = servicePolicyShareWarning(policy, language);

              return (
              <article className="service-catalog-card" key={policy.id}>
                <div className="service-catalog-head">
                  <div>
                    <span className="code-chip">{policy.code}</span>
                    <strong>{policy.name}</strong>
                    <small>
                      {labels.version} {policy.version} · {labels.poolSummary}:{" "}
                      {labels.doctorPool} {policy.doctorPoolPercent}% /{" "}
                      {labels.assistantPool} {policy.assistantPoolPercent}%
                    </small>
                  </div>
                  <div className="service-policy-actions">
                    <StatusPill status={policy.active ? "ACTIVE" : "RETIRED"} />
                    {canMutate && (
                      <form
                        action={deleteCompensationPolicyAction}
                        onSubmit={(event) => {
                          if (!window.confirm(labels.deletePolicyConfirm)) {
                            event.preventDefault();
                          }
                        }}
                      >
                        <input name="policyId" type="hidden" value={policy.id} />
                        <IconButton
                          small className="danger-icon"
                          type="submit"
                          label={
                            language === "vi"
                              ? "Xóa chính sách lương"
                              : "Delete pay policy"
                          }
                        >
                          <Trash2 size={16} />
                        </IconButton>
                      </form>
                    )}
                  </div>
                </div>
                {policyWarning && (
                  <div className="schedule-alert action service-policy-warning">
                    <strong>{labels.warning}</strong>
                    <span>{policyWarning}</span>
                  </div>
                )}
                <div className="service-steps">
                  <span>
                    {labels.consultant}: {policy.consultantSharePercent}%
                  </span>
                  <span>
                    {labels.operator}: {policy.operatorSharePercent}%
                  </span>
                  <span>
                    {labels.clinicalSupport}: {policy.clinicalSupportSharePercent}%
                  </span>
                  <span>
                    {labels.assistantPrimary}: {policy.assistantPrimarySharePercent}%
                  </span>
                  <span>
                    {labels.assistantSecondary}: {policy.assistantSecondarySharePercent}%
                  </span>
                </div>
              </article>
              );
            })
          ) : (
            <EmptyState label={labels.noPolicies} />
          )}
        </div>
      </section>
      )}
    </>
  );
}
