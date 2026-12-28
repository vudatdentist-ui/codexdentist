import { useEffect, useId, useRef, useState } from "react";
import type { BankTransferSettings } from "@/features/integrations/bank-transfer";
import styles from "./BankTransferWorkspace.module.css";

export function BankTransferSettingsPanel({ language = "vi" }: { language?: "vi" | "en" } = {}) {
  const vi = language === "vi", id = useId(), mounted = useRef(true), generation = useRef(0), inFlight = useRef(false);
  const [data, setData] = useState<BankTransferSettings | null>(null);
  const [clinic, setClinic] = useState("");
  const [bankName, setBankName] = useState(""), [accountNumber, setAccountNumber] = useState(""), [recipientName, setRecipientName] = useState("");
  const [confirmed, setConfirmed] = useState(false), [busy, setBusy] = useState(false), [error, setError] = useState(false), [saved, setSaved] = useState(false);
  const clear = () => { setBankName(""); setAccountNumber(""); setRecipientName(""); setConfirmed(false); setSaved(false); setError(false); };
  useEffect(() => {
    mounted.current = true;
    const version = ++generation.current;
    fetch("/api/integrations/bank-transfer/settings", { cache: "no-store", signal: AbortSignal.timeout(15000) })
      .then(async response => { if (!response.ok) throw new Error(); return response.json() as Promise<BankTransferSettings>; })
      .then(value => { if (mounted.current && generation.current === version) { setData(value); setClinic(value.canManageOrganization ? "organization" : value.clinics[0]?.id ?? ""); } })
      .catch(() => { if (mounted.current && generation.current === version) setError(true); });
    // eslint-disable-next-line react-hooks/exhaustive-deps -- a counter, not a DOM ref: the latest value is the one to retire
    return () => { mounted.current = false; generation.current++; };
  }, []);
  const clinicId = clinic === "organization" ? null : clinic;
  const connection = data?.connections.find(c => c.clinicId === clinicId);
  const disabled = busy || !data || data.isDemo || !clinic;
  async function update(action: "save" | "remove" | "enable" | "disable", accountId?: string) {
    if (inFlight.current) return;
    inFlight.current = true; generation.current++;
    setBusy(true); setError(false); setSaved(false);
    try {
      const response = await fetch("/api/integrations/bank-transfer/settings", { method: "POST", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ action, clinicId, accountId, ...(action === "save" ? { bankName, accountNumber, recipientName, accountConfirmed: confirmed } : {}) }), signal: AbortSignal.timeout(15000) });
      if (!response.ok) throw new Error();
      const value = await response.json();
      if (mounted.current) { setData(value); clear(); setSaved(true); }
    } catch { if (mounted.current) setError(true); }
    finally { inFlight.current = false; if (mounted.current) setBusy(false); }
  }
  return <section id="bank-transfer" aria-label={vi ? "Chuyển khoản ngân hàng" : "Bank transfer"} className={styles.panel}>
    <div className={styles.heading}><h3>{vi ? "Chuyển khoản ngân hàng" : "Bank transfer"}</h3></div>
    <p className={styles.description}>{vi ? "Thêm các tài khoản nhận tiền. Khi thu tiền, nhân viên nhập số tiền, chọn tài khoản và mã QR hiện ngay với nội dung có sẵn." : "Add the accounts that receive money. Staff enter an amount and choose an account; the code appears with its message."}</p>
    {error && <p role="alert" className={styles.error}>{vi ? "Chưa tải hoặc lưu được. Kiểm tra quyền truy cập, thông tin tài khoản và thử lại." : "Unable to load or save. Check access and account details, then retry."}</p>}
    {saved && <p role="status" className={styles.success}>{vi ? "Đã lưu. Hãy quét thử một mã để chắc chắn đúng tài khoản." : "Saved. Scan a code once to be sure it is the right account."}</p>}
    {data && <>
      <label className={styles.field} htmlFor={`${id}-clinic`}>{vi ? "Phạm vi áp dụng" : "Scope"}<select id={`${id}-clinic`} value={clinic} disabled={busy || data.isDemo} onChange={e => { setClinic(e.target.value); clear(); }}>
        {data.canManageOrganization && <option value="organization">{vi ? "Toàn bộ phòng khám" : "Entire organization"}</option>}
        {data.clinics.map(c => <option key={c.id} value={c.id}>{c.name}</option>)}
      </select></label>
      {!!connection?.accounts.length && <ul className={styles.history} aria-label={vi ? "Tài khoản đã thêm" : "Saved accounts"}>
        {connection.accounts.map(a => <li key={a.id} className={styles.orderTop}><strong>{a.bankName} · …{a.lastDigits}</strong>
          <button type="button" className={styles.secondary} disabled={disabled} aria-label={`${vi ? "Xóa" : "Remove"} ${a.bankName} …${a.lastDigits}`}
            onClick={() => { if (window.confirm(vi ? `Xóa tài khoản ${a.bankName} …${a.lastDigits}?` : `Remove account ${a.bankName} …${a.lastDigits}?`)) void update("remove", a.id); }}>{vi ? "Xóa" : "Remove"}</button></li>)}
      </ul>}
      {connection?.configured && !connection.enabled && <p className={styles.note}>{vi ? "Chuyển khoản đang tắt cho phạm vi này." : "Bank transfer is off for this scope."}</p>}
      <fieldset disabled={disabled} className={styles.credentials}><legend>{vi ? "Thêm tài khoản" : "Add an account"}</legend>
        <label className={styles.field} htmlFor={`${id}-bank`}>{vi ? "Ngân hàng" : "Bank"}<select id={`${id}-bank`} value={bankName} onChange={e => setBankName(e.target.value)}>
          <option value="">{vi ? "Chọn ngân hàng" : "Choose a bank"}</option>
          {data.banks.map(b => <option key={b} value={b}>{b}</option>)}</select></label>
        <label className={styles.field} htmlFor={`${id}-account`}>{vi ? "Số tài khoản" : "Account number"}<input id={`${id}-account`} value={accountNumber} onChange={e => setAccountNumber(e.target.value.replace(/\s/g, ""))} maxLength={19} autoComplete="off" /></label>
        <label className={styles.field} htmlFor={`${id}-name`}>{vi ? "Chủ tài khoản" : "Account holder"}<input id={`${id}-name`} value={recipientName} onChange={e => setRecipientName(e.target.value)} maxLength={100} autoComplete="off" /></label>
        <label><input type="checkbox" checked={confirmed} onChange={e => setConfirmed(e.target.checked)} /> {vi ? "Tôi đã đối chiếu ngân hàng, số tài khoản và chủ tài khoản trên ứng dụng ngân hàng." : "I checked the bank, account number and holder in the banking app."}</label>
        <div className={styles.actions}><button className={styles.primary} disabled={disabled || !confirmed || !bankName || !accountNumber || !recipientName} onClick={() => void update("save")} type="button">{vi ? "Thêm tài khoản" : "Add account"}</button></div>
      </fieldset>
      {connection?.configured && <button type="button" className={styles.secondary} disabled={disabled} onClick={() => void update(connection.enabled ? "disable" : "enable")}>{connection.enabled ? (vi ? "Tắt chuyển khoản" : "Turn off bank transfer") : (vi ? "Bật chuyển khoản" : "Turn on bank transfer")}</button>}
      <p className={styles.note}>{vi ? "Chi nhánh dùng được tài khoản của mình và tài khoản chung. Mã QR không ghi nhận khoản thu: chỉ ghi phiếu thu khi tiền đã vào tài khoản." : "A clinic can use its own accounts and the shared ones. A code records no payment: record a receipt only when the money has arrived."}</p>
    </>}
  </section>;
}
