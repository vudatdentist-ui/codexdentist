import { useState } from "react";
import { MoneyInput } from "@/components/MoneyInput";
import { Button } from "@/shared/ui";
import { recordPatientReceiptAction } from "@/spa/actions/billing";
import { BankTransferQr } from "@/workspaces/integrations/BankTransferQr";
import { collectionMethodLabel, type JourneyReceiptMethod } from "./billing-shared";
import type { BillingPanelModel } from "./billing-model";

const methods: JourneyReceiptMethod[] = ["cash", "card", "bank_transfer"];

export function PatientReceiptForm({ patientId, bt, reasonLabel, canMutate, language }: Pick<BillingPanelModel, "bt" | "canMutate" | "language"> & { patientId: string; reasonLabel: string }) {
    const [amount, setAmount] = useState("");
    const [method, setMethod] = useState<JourneyReceiptMethod>("cash");
    return (<>
        <form action={recordPatientReceiptAction} className="billing-balance-form">
          <input name="patientId" type="hidden" value={patientId}/>
          <label>
            {bt.patientReceiptTitle}
            <MoneyInput name="amount" placeholder={bt.collectionAmount} onValueChange={setAmount} required/>
          </label>
          <label>
            {bt.collectionMethod}
            <select name="method" value={method} onChange={(event) => setMethod(methods.find((kind) => kind === event.target.value) ?? "cash")} required>
              {methods.map((kind) => (<option value={kind} key={kind}>{collectionMethodLabel(kind, language)}</option>))}
            </select>
          </label>
          <label>{reasonLabel}<input name="reference" placeholder={reasonLabel}/></label>
          <Button variant="primary" type="submit" disabled={!canMutate}>
            {bt.recordReceiptOnly}
          </Button>
        </form>
        {method === "bank_transfer" && canMutate && (<BankTransferQr patientId={patientId} amount={Number(amount)} language={language}/>)}
      </>);
}
