import { useEffect, useState } from "react";
import { FormTemplatePrintActions } from "@/components/FormTemplatePrintActions";
import { InvoicePrintActions } from "@/components/InvoicePrintActions";
import { PrescriptionTemplatePrintActions } from "@/components/PrescriptionTemplatePrintActions";
import { formatVnd } from "@/lib/data";
import type { FormsWorkspace } from "@/lib/forms-types";
import { prescriptionGenderLabel as genderLabel } from "@/lib/patient-presentation";
import type { PatientWorkspace } from "@/lib/patient-types";
import type { AppSession } from "@/lib/session";
import { fetchRustJson, SpaApiError } from "../api";
import { navigateTo, useSearchParams } from "../shims/next-navigation";

type PrintableInvoice = {
  id: string;
  clinicName: string;
  clinicCity: string;
  patient: string;
  patientPhone: string | null;
  patientEmail: string | null;
  status: string;
  issuedAt: string;
  due: string;
  amount: number;
  paidAmount?: number;
  items: Array<{ serviceCode?: string | null; description: string; amount: number }>;
  payments: Array<{ paidAt: string; amount: number; method: string; reference?: string | null }>;
};

type PrintablePrescription = {
  prescriptionNo?: string;
  status?: string;
  clinicName: string | null;
  organizationName: string;
  clinicAddress: string | null;
  clinicCity: string | null;
  clinicPhone: string | null;
  signedAt?: string | null;
  signedAtIso?: string | null;
  createdAt: string;
  createdAtIso?: string | null;
  patientName: string | null;
  patientDateOfBirth: string | null;
  patientAge: number | null;
  patientGender: string | null;
  patientNationalId: string | null;
  patientPhone: string | null;
  patientGuardianName: string | null;
  patientAddress: string | null;
  diagnosis: string | null;
  notes: string | null;
  prescriberName: string;
  items: Array<{
    id: string;
    drugName: string;
    sig: string | null;
    instructions?: string | null;
    quantity: string | null;
  }>;
};

export function SpaBillingPrintPage({ invoiceNo }: { invoiceNo: string }) {
  const [session, setSession] = useState<AppSession | null>(null);
  const [invoice, setInvoice] = useState<PrintableInvoice | null>(null);
  const [notFound, setNotFound] = useState(false);

  useEffect(() => {
    let cancelled = false;
    async function load() {
      try {
        const [me, data] = await Promise.all([
          fetchRustJson<{ session: AppSession }>("/auth/me"),
          fetchRustJson<PrintableInvoice>(`/billing/print/${encodeURIComponent(invoiceNo)}`),
        ]);
        if (cancelled) return;
        setSession(me.session);
        setInvoice(data);
      } catch (err) {
        if (cancelled) return;
        if (err instanceof SpaApiError && err.status === 401) {
          navigateTo(`/login?next=${encodeURIComponent(`/billing/print/${invoiceNo}`)}`, {
            replace: true,
          });
          return;
        }
        setNotFound(true);
      }
    }
    void load();
    return () => {
      cancelled = true;
    };
  }, [invoiceNo]);

  if (notFound) {
    return (
      <main className="print-shell">
        <p>Không tìm thấy hóa đơn.</p>
      </main>
    );
  }
  if (!invoice || !session) {
    return (
      <main className="print-shell" aria-busy="true">
        <p>Đang tải hóa đơn...</p>
      </main>
    );
  }

  const paidAmount = invoice.paidAmount ?? (invoice.status === "Paid" ? invoice.amount : 0);
  const balance = invoice.amount - paidAmount;

  return (
    <main className="print-shell">
      <InvoicePrintActions />
      <article className="invoice-template">
        <header className="invoice-template-header">
          <div>
            <p className="eyebrow">Clinic invoice</p>
            <h1>{invoice.id}</h1>
          </div>
          <div className="invoice-brand">
            <img src="/icons/codexmed-icon.svg" alt="" aria-hidden="true" />
            <strong>Codexdentist</strong>
            <span>SMART DENTAL SOLUTIONS</span>
          </div>
        </header>

        <section className="invoice-meta-grid">
          <div>
            <span>Clinic</span>
            <strong>{invoice.clinicName}</strong>
            <small>{invoice.clinicCity}</small>
          </div>
          <div>
            <span>Patient</span>
            <strong>{invoice.patient}</strong>
            <small>{invoice.patientPhone ?? "No phone on file"}</small>
            {invoice.patientEmail && <small>{invoice.patientEmail}</small>}
          </div>
          <div>
            <span>Invoice status</span>
            <strong>{invoice.status}</strong>
            <small>Issued {invoice.issuedAt}</small>
            <small>Due {invoice.due}</small>
          </div>
        </section>

        <section className="invoice-total-band">
          <div>
            <span>Total</span>
            <strong>{formatVnd(invoice.amount)}</strong>
          </div>
          <div>
            <span>Paid</span>
            <strong>{formatVnd(paidAmount)}</strong>
          </div>
          <div>
            <span>Balance due</span>
            <strong>{formatVnd(balance)}</strong>
          </div>
        </section>

        <section className="invoice-ledger">
          <div className="invoice-ledger-row head">
            <span>Description</span>
            <span>Amount</span>
          </div>
          {invoice.items.length ? (
            invoice.items.map((item) => (
              <div
                className="invoice-ledger-row"
                key={`${item.serviceCode ?? "manual"}-${item.description}-${item.amount}`}
              >
                <span>
                  {item.serviceCode ? `${item.serviceCode} - ` : ""}
                  {item.description}
                </span>
                <strong>{formatVnd(item.amount)}</strong>
              </div>
            ))
          ) : (
            <div className="invoice-ledger-row">
              <span>Dental services and treatment charges</span>
              <strong>{formatVnd(invoice.amount)}</strong>
            </div>
          )}
        </section>

        <section className="invoice-ledger">
          <div className="invoice-ledger-row head">
            <span>Payment history</span>
            <span>Amount</span>
          </div>
          {invoice.payments.length ? (
            invoice.payments.map((payment) => (
              <div
                className="invoice-ledger-row"
                key={`${payment.paidAt}-${payment.amount}-${payment.method}`}
              >
                <span>
                  {payment.paidAt} - {payment.method}
                  {payment.reference ? ` - ${payment.reference}` : ""}
                </span>
                <strong>{formatVnd(payment.amount)}</strong>
              </div>
            ))
          ) : (
            <div className="invoice-ledger-row muted">
              <span>No payment recorded</span>
              <strong>{formatVnd(0)}</strong>
            </div>
          )}
        </section>

        <section className="invoice-notes-grid">
          <div>
            <strong>Payment instructions</strong>
            <p>
              Please reference invoice {invoice.id} when paying by bank transfer or card terminal.
              Front desk should reconcile this invoice before end of day close.
            </p>
          </div>
          <div>
            <strong>Accounting note</strong>
            <p>
              This document supports clinic workflow review and patient payment collection. Issue
              statutory tax invoices through the clinic accounting system when required.
            </p>
          </div>
        </section>

        <footer className="invoice-signature-grid">
          <div>
            <span>Prepared by</span>
            <strong>{session.fullName}</strong>
          </div>
          <div>
            <span>Patient signature</span>
            <strong>&nbsp;</strong>
          </div>
        </footer>
      </article>
    </main>
  );
}

export function SpaPharmacyPrintPage({ prescriptionNo }: { prescriptionNo: string }) {
  const [prescription, setPrescription] = useState<PrintablePrescription | null>(null);
  const [notFound, setNotFound] = useState(false);

  useEffect(() => {
    let cancelled = false;
    async function load() {
      try {
        const data = await fetchRustJson<PrintablePrescription>(
          `/pharmacy/print/${encodeURIComponent(prescriptionNo)}`,
        );
        if (cancelled) return;
        setPrescription(data);
      } catch (err) {
        if (cancelled) return;
        if (err instanceof SpaApiError && err.status === 401) {
          navigateTo(`/login?next=${encodeURIComponent(`/pharmacy/print/${prescriptionNo}`)}`, {
            replace: true,
          });
          return;
        }
        setNotFound(true);
      }
    }
    void load();
    return () => {
      cancelled = true;
    };
  }, [prescriptionNo]);

  if (notFound) return <main className="prescription-print-page">Không tìm thấy đơn thuốc.</main>;
  if (!prescription) return <main className="prescription-print-page">Đang tải đơn thuốc...</main>;

  const dp = dateParts(prescription.signedAtIso ?? prescription.createdAtIso ?? null);

  return (
    <main className="prescription-print-page">
      <style>{PRESCRIPTION_PRINT_CSS}</style>
      <header className="clinic-head">
        <div>
          <p className="clinic-name">{prescription.clinicName || prescription.organizationName}</p>
          <p>{prescription.organizationName}</p>
          <p>Địa chỉ: {prescription.clinicAddress || prescription.clinicCity || "-"}</p>
          <p>Điện thoại: {prescription.clinicPhone || "-"}</p>
        </div>
        <div className="rx-meta">
          <p>
            Số đơn: <strong>{prescription.prescriptionNo}</strong>
          </p>
          <p>Ngày kê: {prescription.signedAt ?? prescription.createdAt}</p>
        </div>
      </header>
      <h1>Đơn thuốc</h1>
      <section className="patient-grid">
        <div className="patient-cell">
          <p className="label">Họ tên người bệnh</p>
          <p className="value">{prescription.patientName}</p>
        </div>
        <div className="patient-cell">
          <p className="label">Ngày sinh / tuổi</p>
          <p>
            {[
              prescription.patientDateOfBirth,
              prescription.patientAge ? `${prescription.patientAge} tuổi` : null,
            ]
              .filter(Boolean)
              .join(" - ") || "-"}
          </p>
        </div>
        <div className="patient-cell">
          <p className="label">Giới tính</p>
          <p>{genderLabel(prescription.patientGender) ?? "-"}</p>
        </div>
        <div className="patient-cell">
          <p className="label">Mã định danh/CCCD</p>
          <p>{prescription.patientNationalId ?? "-"}</p>
        </div>
        <div className="patient-cell">
          <p className="label">Điện thoại</p>
          <p>{prescription.patientPhone ?? "-"}</p>
        </div>
        <div className="patient-cell">
          <p className="label">Người giám hộ</p>
          <p>{prescription.patientGuardianName ?? "-"}</p>
        </div>
        <div className="patient-cell patient-address">
          <p className="label">Địa chỉ liên hệ</p>
          <p>{prescription.patientAddress ?? "-"}</p>
        </div>
      </section>
      <section className="diagnosis">
        <span className="label">Chẩn đoán: </span>
        <strong>{prescription.diagnosis ?? "-"}</strong>
      </section>
      <table className="rx-table">
        <thead>
          <tr>
            <th className="stt">STT</th>
            <th>Thuốc, hàm lượng/nồng độ, cách dùng</th>
            <th className="qty">Số lượng</th>
          </tr>
        </thead>
        <tbody>
          {prescription.items.map((item, index) => (
            <tr key={item.id}>
              <td className="stt">{index + 1}</td>
              <td>
                <div className="drug-name">{item.drugName}</div>
                <div className="drug-use">
                  {[item.sig, item.instructions].filter(Boolean).join("\n")}
                </div>
              </td>
              <td className="qty">{item.quantity ?? ""}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <section className="footer-grid">
        <div>
          <div className="footer-note">
            <p>
              <strong>Lời dặn:</strong>
            </p>
            <p>
              {prescription.notes ??
                "Dùng thuốc đúng hướng dẫn. Tái khám hoặc liên hệ cơ sở khám chữa bệnh nếu có dấu hiệu bất thường."}
            </p>
          </div>
          <p className="small-note">
            Khi tái khám, người bệnh mang theo đơn này và thông báo mọi phản ứng bất lợi nếu có.
          </p>
        </div>
        <div className="signature">
          <p>
            Ngày {dp.day} tháng {dp.month} năm {dp.year}
          </p>
          <p>
            <strong>Người kê đơn</strong>
          </p>
          <p className="small-note">(Ký, ghi rõ họ tên)</p>
          <div className="signature-space" />
          <p className="prescriber">{prescription.prescriberName}</p>
        </div>
      </section>
    </main>
  );
}

export function SpaPharmacyTemplatePrintPage({ templateId }: { templateId: string }) {
  const searchParams = useSearchParams();
  const patientId = searchParams.get("patientId");
  const [prescription, setPrescription] = useState<PrintablePrescription | null>(null);
  const [notFound, setNotFound] = useState(false);

  useEffect(() => {
    let cancelled = false;
    async function load() {
      try {
        const data = await fetchRustJson<PrintablePrescription>(
          `/pharmacy/template-print/${encodeURIComponent(templateId)}`,
          patientId ? { patientId } : undefined,
        );
        if (cancelled) return;
        setPrescription(data);
      } catch (err) {
        if (cancelled) return;
        if (err instanceof SpaApiError && err.status === 401) {
          navigateTo(
            `/login?next=${encodeURIComponent(`/pharmacy/template-print/${templateId}`)}`,
            { replace: true },
          );
          return;
        }
        setNotFound(true);
      }
    }
    void load();
    return () => {
      cancelled = true;
    };
  }, [templateId, patientId]);

  if (notFound) return <main className="prescription-print-page">Không tìm thấy mẫu đơn thuốc.</main>;
  if (!prescription) return <main className="prescription-print-page">Đang tải mẫu đơn thuốc...</main>;

  return (
    <main className="prescription-print-page">
      <style>{PRESCRIPTION_PRINT_CSS}</style>
      <PrescriptionTemplatePrintActions />
      <header className="clinic-head">
        <div>
          <p className="clinic-name">{prescription.clinicName || prescription.organizationName}</p>
          <p>{prescription.organizationName}</p>
          <p>Địa chỉ: {prescription.clinicAddress || prescription.clinicCity || "-"}</p>
          <p>Điện thoại: {prescription.clinicPhone || "-"}</p>
        </div>
        <div className="rx-meta">
          <p>Ngày in: {prescription.createdAt}</p>
        </div>
      </header>
      <h1>Đơn thuốc</h1>
      <section className="patient-grid">
        <div className="patient-cell">
          <p className="label">Họ tên người bệnh</p>
          <p className="value">{prescription.patientName || "........................................"}</p>
        </div>
        <div className="patient-cell">
          <p className="label">Ngày sinh / tuổi</p>
          <p>
            {[
              prescription.patientDateOfBirth,
              prescription.patientAge ? `${prescription.patientAge} tuổi` : "",
            ]
              .filter(Boolean)
              .join(" - ") || "................"}
          </p>
        </div>
        <div className="patient-cell">
          <p className="label">Giới tính</p>
          <p>{genderLabel(prescription.patientGender) ?? "................"}</p>
        </div>
        <div className="patient-cell">
          <p className="label">Mã định danh/CCCD</p>
          <p>{prescription.patientNationalId || "................"}</p>
        </div>
        <div className="patient-cell">
          <p className="label">Điện thoại</p>
          <p>{prescription.patientPhone || "................"}</p>
        </div>
        <div className="patient-cell">
          <p className="label">Người giám hộ</p>
          <p>{prescription.patientGuardianName || "................"}</p>
        </div>
        <div className="patient-cell patient-address">
          <p className="label">Địa chỉ liên hệ</p>
          <p>{prescription.patientAddress || "................................................................................"}</p>
        </div>
      </section>
      <section className="diagnosis">
        <span className="label">Chẩn đoán: </span>
        <strong>{prescription.diagnosis || "................................................................................"}</strong>
      </section>
      <table className="rx-table">
        <thead>
          <tr>
            <th className="stt">STT</th>
            <th>Thuốc, hàm lượng/nồng độ, cách dùng</th>
            <th className="qty">Số lượng</th>
          </tr>
        </thead>
        <tbody>
          {prescription.items.map((item, index) => (
            <tr key={item.id}>
              <td className="stt">{index + 1}</td>
              <td>
                <div className="drug-name">{item.drugName}</div>
                <div className="drug-use">{item.sig}</div>
              </td>
              <td className="qty">{item.quantity ?? ""}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <section className="footer-grid">
        <div>
          <div className="footer-note">
            <p>
              <strong>Lời dặn:</strong>
            </p>
            <p>
              {prescription.notes ||
                "Dùng thuốc đúng hướng dẫn. Tái khám hoặc liên hệ cơ sở khám chữa bệnh nếu có dấu hiệu bất thường."}
            </p>
          </div>
          <p className="small-note">
            Khi tái khám, người bệnh mang theo đơn này và thông báo mọi phản ứng bất lợi nếu có.
          </p>
        </div>
        <div className="signature">
          <p>Ngày ...... tháng ...... năm ........</p>
          <p>
            <strong>Người kê đơn</strong>
          </p>
          <p className="small-note">(Ký, ghi rõ họ tên)</p>
          <div className="signature-space" />
          <p className="prescriber">{prescription.prescriberName}</p>
        </div>
      </section>
    </main>
  );
}

export function SpaFormTemplatePrintPage({ templateId }: { templateId: string }) {
  const searchParams = useSearchParams();
  const patientId = searchParams.get("patientId");
  const [session, setSession] = useState<AppSession | null>(null);
  const [formsWs, setFormsWs] = useState<FormsWorkspace | null>(null);
  const [patientsWs, setPatientsWs] = useState<PatientWorkspace | null>(null);
  const [notFound, setNotFound] = useState(false);

  useEffect(() => {
    let cancelled = false;
    async function load() {
      try {
        const [me, forms, patients] = await Promise.all([
          fetchRustJson<{ session: AppSession }>("/auth/me"),
          fetchRustJson<FormsWorkspace>("/workspaces/forms"),
          patientId
            ? fetchRustJson<PatientWorkspace>("/workspaces/patients").catch(() => null)
            : Promise.resolve(null),
        ]);
        if (cancelled) return;
        setSession(me.session);
        setFormsWs(forms);
        setPatientsWs(patients);
      } catch (err) {
        if (cancelled) return;
        if (err instanceof SpaApiError && err.status === 401) {
          navigateTo(`/login?next=${encodeURIComponent(`/forms/template-print/${templateId}`)}`, {
            replace: true,
          });
          return;
        }
        setNotFound(true);
      }
    }
    void load();
    return () => {
      cancelled = true;
    };
  }, [templateId, patientId]);

  if (notFound) return <main className="print-page">Không tìm thấy biểu mẫu.</main>;
  if (!session || !formsWs) return <main className="print-page">Đang tải biểu mẫu...</main>;

  const template = formsWs.templates.find((item) => item.id === templateId);
  if (!template) return <main className="print-page">Không tìm thấy biểu mẫu.</main>;

  const patient = patientId
    ? patientsWs?.patients.find((p) => p.id === patientId) ?? null
    : null;
  const activeClinic =
    session.clinics.find((c) => c.id === session.activeClinicId) ?? session.clinics[0];
  const printedAt = new Intl.DateTimeFormat("vi-VN", {
    dateStyle: "medium",
    timeStyle: "short",
    timeZone: "Asia/Ho_Chi_Minh",
  }).format(new Date());

  return (
    <main className="print-page">
      <style>{FORM_PRINT_CSS}</style>
      <FormTemplatePrintActions />
      <header>
        <div>
          <p className="muted">{session.organizationName}</p>
          <h1>{template.name}</h1>
          <p>
            {activeClinic?.name ?? session.organizationName} - {activeClinic?.city ?? ""}
          </p>
        </div>
        <div>
          <p>
            <strong>
              {template.code} v{template.version}
            </strong>
          </p>
          <p className="muted">{template.type}</p>
          <p className="muted">Ngày in: {printedAt}</p>
        </div>
      </header>
      <section className="grid">
        <div className="box">
          <h2>Bệnh nhân</h2>
          <p>Họ tên</p>
          <div className="line">{patient?.name ?? ""}</div>
          <p>Tuổi</p>
          <div className="line">{patient?.age ? `${patient.age}` : ""}</div>
          <p>Điện thoại</p>
          <div className="line">{patient?.phone ?? ""}</div>
        </div>
        <div className="box">
          <h2>Thông tin khám</h2>
          <p>Lý do khám / chẩn đoán</p>
          <div className="line">{patient?.visitReason ?? ""}</div>
          <p>Địa chỉ</p>
          <div className="line">{patient?.address ?? ""}</div>
        </div>
      </section>
      <h2>Nội dung biểu mẫu</h2>
      <section className="form-body">{template.body || " "}</section>
      {template.requiresSignature && (
        <section className="signature-row">
          <div>Bệnh nhân / người đại diện</div>
          <div>Nhân viên phòng khám</div>
        </section>
      )}
    </main>
  );
}

function dateParts(iso: string | null) {
  const date = iso ? new Date(iso) : new Date();
  return {
    day: String(date.getDate()).padStart(2, "0"),
    month: String(date.getMonth() + 1).padStart(2, "0"),
    year: String(date.getFullYear()),
  };
}

const PRESCRIPTION_PRINT_CSS = `
  @page { size: A4; margin: 14mm; }
  * { box-sizing: border-box; }
  body { background: #eef2f7; color: #111827; font-family: "Times New Roman", Times, serif; font-size: 14px; line-height: 1.35; }
  .prescription-print-page { width: 210mm; min-height: 297mm; margin: 24px auto; background: white; padding: 16mm; border: 1px solid #d1d5db; }
  .print-actions { display: flex; gap: 10px; margin-bottom: 14px; }
  .print-actions a, .print-actions button { min-height: 34px; border-radius: 6px; border: 1px solid #9ca3af; background: white; color: #111827; padding: 0 12px; font-weight: 700; text-decoration: none; }
  .print-actions button { background: #0f766e; border-color: #0f766e; color: white; }
  .clinic-head { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: 18px; border-bottom: 1.5px solid #111827; padding-bottom: 10px; }
  .clinic-head p, .rx-meta p, .patient-grid p, .footer-note p { margin: 2px 0; }
  .clinic-name { font-size: 15px; font-weight: 700; text-transform: uppercase; }
  .rx-meta { text-align: right; white-space: nowrap; }
  h1 { font-size: 25px; letter-spacing: .08em; margin: 18px 0 12px; text-align: center; text-transform: uppercase; }
  .patient-grid { border: 1px solid #111827; display: grid; grid-template-columns: 1.1fr .55fr .55fr; margin-bottom: 12px; }
  .patient-cell { min-height: 30px; padding: 6px 8px; border-bottom: 1px solid #111827; border-right: 1px solid #111827; }
  .patient-cell:nth-child(3), .patient-cell:nth-child(6), .patient-address { border-right: 0; }
  .patient-address { grid-column: 1 / -1; border-bottom: 0; }
  .label { color: #374151; font-size: 12px; text-transform: uppercase; }
  .value { font-weight: 700; }
  .diagnosis { border: 1px solid #111827; min-height: 42px; padding: 8px; margin-bottom: 14px; }
  .rx-table { border-collapse: collapse; width: 100%; }
  .rx-table th, .rx-table td { border: 1px solid #111827; padding: 7px 8px; vertical-align: top; }
  .rx-table th { background: #f3f4f6; text-align: left; }
  .rx-table .stt { text-align: center; width: 36px; }
  .rx-table .qty { text-align: center; width: 92px; white-space: nowrap; }
  .drug-name { font-weight: 700; }
  .drug-use { margin-top: 4px; white-space: pre-line; }
  .footer-grid { display: grid; grid-template-columns: minmax(0, 1fr) 220px; gap: 32px; margin-top: 22px; }
  .footer-note { border: 1px solid #111827; min-height: 72px; padding: 8px; }
  .signature { text-align: center; }
  .signature-space { height: 72px; }
  .prescriber { font-weight: 700; }
  .small-note { color: #4b5563; font-size: 12px; margin-top: 14px; }
  @media print {
    body { background: white; }
    .prescription-print-page { border: 0; margin: 0; padding: 0; width: auto; min-height: auto; }
    .print-actions { display: none; }
  }
`;

const FORM_PRINT_CSS = `
  body { background: #f5f7fb; color: #101828; font-family: Arial, sans-serif; }
  .print-page { max-width: 820px; margin: 32px auto; background: white; padding: 40px; border: 1px solid #d0d5dd; }
  .print-actions { display: flex; gap: 10px; margin-bottom: 18px; }
  .print-actions a, .print-actions button { min-height: 36px; border-radius: 8px; border: 1px solid #d0d5dd; background: white; color: #101828; padding: 0 12px; font-weight: 700; text-decoration: none; }
  .print-actions button { background: #0f766e; border-color: #0f766e; color: white; }
  header { display: flex; justify-content: space-between; gap: 24px; border-bottom: 2px solid #101828; padding-bottom: 18px; }
  h1 { margin: 0; font-size: 26px; }
  h2 { font-size: 15px; margin: 24px 0 8px; text-transform: uppercase; letter-spacing: .04em; }
  p { margin: 4px 0; }
  .muted { color: #667085; }
  .grid { display: grid; grid-template-columns: 1fr 1fr; gap: 16px; margin-top: 20px; }
  .box { border: 1px solid #d0d5dd; padding: 12px; min-height: 104px; }
  .line { border-bottom: 1px dotted #98a2b3; min-height: 22px; }
  .form-body { border: 1px solid #d0d5dd; padding: 16px; line-height: 1.6; min-height: 220px; white-space: pre-wrap; }
  .signature-row { display: grid; grid-template-columns: 1fr 1fr; gap: 48px; margin-top: 56px; }
  .signature-row div { min-height: 112px; border-top: 1px solid #101828; padding-top: 8px; text-align: center; }
  @media print { body { background: white; } .print-page { margin: 0; border: 0; max-width: none; } .print-actions { display: none; } }
`;
