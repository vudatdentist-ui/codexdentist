import { useState } from "react";
import { MoneyInput } from "@/components/MoneyInput";
import { MAX_BANK_TRANSFER_VND } from "@/domains/revenue/bank-transfer";
import { WorkspaceDialog } from "@/shared/ui";
import { BankTransferQr } from "./BankTransferQr";
import styles from "./BankTransferWorkspace.module.css";
type Props = { patientId: string; invoiceNo: string; balance: number; language: "vi" | "en" };
export function BankTransferInvoiceDialog(props: Props) {
  return <InvoiceDialog key={JSON.stringify([props.patientId, props.invoiceNo, props.balance])} {...props} />;
}
function InvoiceDialog({ patientId, invoiceNo, balance, language }: Props) {
  const vi = language === "vi", most = Math.max(0, Math.min(Math.floor(balance), MAX_BANK_TRANSFER_VND));
  const [open, setOpen] = useState(false), [amount, setAmount] = useState(String(most));
  const money = (n: number) => `${n.toLocaleString(vi ? "vi-VN" : "en-GB")} ₫`;
  return <>
    <button type="button" className={styles.secondary} disabled={balance <= 0} onClick={() => setOpen(true)}>
      {vi ? "QR chuyển khoản" : "Bank transfer QR"}</button>
    <WorkspaceDialog open={open} onClose={() => setOpen(false)} title={`${vi ? "QR chuyển khoản" : "Bank transfer QR"} · ${invoiceNo}`}
      closeLabel={vi ? "Đóng" : "Close"} className={styles.dialog}>
      {open && <div className={styles.payment}>
        <label className={styles.field}>{vi ? "Số tiền chuyển (VND)" : "Transfer amount (VND)"}
          <MoneyInput name="amount" value={amount} onValueChange={setAmount} /></label>
        {Number(amount) > most
          ? <p role="alert" className={styles.error}>{vi ? `Hóa đơn chỉ còn ${money(most)}.` : `Only ${money(most)} is still owed.`}</p>
          : <BankTransferQr patientId={patientId} invoiceNo={invoiceNo} amount={Number(amount)} language={language} />}
      </div>}
    </WorkspaceDialog>
  </>;
}
