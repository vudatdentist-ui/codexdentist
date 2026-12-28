import { useEffect, useId, useState } from "react";
import type { BankAccountLabel, BankTransferInstructions } from "@/features/integrations/bank-transfer";
import { MAX_BANK_TRANSFER_VND } from "@/domains/revenue/bank-transfer";
import styles from "./BankTransferWorkspace.module.css";

type Props = { patientId: string; invoiceNo?: string; amount: number; language: "vi" | "en" };
type Problem = "none" | "account" | "other";

/** The code follows the amount and the chosen account. It asks for money and records nothing. */
export function BankTransferQr({ patientId, invoiceNo, amount, language }: Props) {
  const vi = language === "vi", id = useId();
  const [accounts, setAccounts] = useState<BankAccountLabel[]>([]);
  const [accountId, setAccountId] = useState("");
  const [shown, setShown] = useState<{ data: BankTransferInstructions; image: string } | null>(null);
  const [problem, setProblem] = useState<Problem>("none");
  const [round, setRound] = useState(0);
  const valid = Number.isInteger(amount) && amount > 0 && amount <= MAX_BANK_TRANSFER_VND;

  useEffect(() => {
    // A code for another amount, account or patient must not stay on the screen.
    setShown(null); setProblem("none");
    if (!valid) return;
    const request = new AbortController();
    const typing = setTimeout(async () => {
      try {
        const response = await fetch("/api/integrations/bank-transfer/qr", { method: "POST", headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ patientId, invoiceNo, amount, accountId: accountId || undefined }),
          signal: AbortSignal.any([request.signal, AbortSignal.timeout(15000)]) });
        if (!response.ok) {
          const missing = response.status === 409 && (await response.text()).includes("not configured");
          if (request.signal.aborted) return;
          if (missing && accountId) setAccountId("");
          else setProblem(missing ? "account" : "other");
          return;
        }
        const data: BankTransferInstructions = await response.json();
        const qr = await import("qrcode");
        const image = await qr.toDataURL(data.payload, { width: 320, margin: 4, errorCorrectionLevel: "M" });
        if (request.signal.aborted) return;
        setAccounts(data.accounts); setShown({ data, image });
      } catch { if (!request.signal.aborted) setProblem("other"); }
    }, 400);
    return () => { clearTimeout(typing); request.abort(); };
  }, [patientId, invoiceNo, amount, accountId, valid, round]);

  // The balance or the account can change while a tab stays open, so the code is made again.
  useEffect(() => {
    if (!shown) return;
    const timer = setTimeout(() => setRound((n) => n + 1), 300000);
    return () => clearTimeout(timer);
  }, [shown]);

  const money = (n: number) => `${n.toLocaleString(vi ? "vi-VN" : "en-GB")} ₫`;
  const data = shown?.data;
  return <div className={styles.payment} role="group" aria-label={vi ? "Mã QR chuyển khoản" : "Bank transfer code"}>
    {accounts.length > 1 && <label className={styles.field} htmlFor={`${id}-account`}>{vi ? "Tài khoản nhận tiền" : "Receiving account"}
      <select id={`${id}-account`} value={accountId || data?.accountId || accounts[0].id} onChange={(e) => setAccountId(e.target.value)}>
        {accounts.map((a) => <option key={a.id} value={a.id}>{a.bankName} · …{a.lastDigits}</option>)}
      </select></label>}
    {!valid && <p className={styles.note}>{vi ? `Nhập số tiền từ 1 đến ${money(MAX_BANK_TRANSFER_VND)} để hiện mã QR.` : `Enter an amount from 1 to ${money(MAX_BANK_TRANSFER_VND)} to show the code.`}</p>}
    {valid && !shown && problem === "none" && <p role="status">{vi ? "Đang tạo mã…" : "Creating the code…"}</p>}
    {problem === "account" && <p role="alert" className={styles.error}>{vi ? "Chưa có tài khoản nhận tiền. Người quản lý thêm trong Thiết lập, mục Tích hợp & Thông báo." : "No receiving account yet. A manager adds one in Settings, Integrations & Notifications."}</p>}
    {problem === "other" && <p role="alert" className={styles.error}>{vi ? "Chưa tạo được mã. Số nợ có thể đã đổi. " : "The code was not created. The balance may have changed. "}
      <button type="button" className={styles.secondary} onClick={() => setRound((n) => n + 1)}>{vi ? "Thử lại" : "Try again"}</button></p>}
    {shown && data && <div className={styles.code}>
      {/* Local data URL only: no bank information is sent to an image service. */}
      <img src={shown.image} width={320} height={320} className={styles.qr} alt={vi ? "Mã QR hướng dẫn chuyển khoản" : "Bank transfer instructions QR"} />
      <dl>
        <dt>{vi ? "Ngân hàng" : "Bank"}</dt><dd>{data.bankName}</dd>
        <dt>{vi ? "Số tài khoản" : "Account number"}</dt><dd>{data.accountNumber}</dd>
        <dt>{vi ? "Chủ tài khoản" : "Account holder"}</dt><dd>{data.recipientName}</dd>
        <dt>{vi ? "Số tiền" : "Amount"}</dt><dd className={styles.amount}>{money(data.amount)}</dd>
        <dt>{vi ? "Nội dung" : "Message"}</dt><dd>{data.memo}</dd>
      </dl>
      <p role="status" className={styles.note}>{vi ? "Mã này chưa ghi nhận khoản thu. Kiểm tra tiền đã vào tài khoản rồi mới ghi phiếu thu." : "This code records no payment. Check that the money arrived before recording a receipt."}</p>
    </div>}
  </div>;
}
