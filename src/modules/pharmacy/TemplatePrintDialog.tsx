import { Printer, X } from "lucide-react";
import Link from "@/shared/navigation/Link";
import { Button, IconButton, OperationalDialog } from "@/shared/ui";
import type { PharmacyModel } from "./pharmacy-model";

type Props = Pick<PharmacyModel, "language" | "patients" | "printPatientId" | "printingTemplate" | "setPrintPatientId" | "setPrintingTemplateId" | "text">;

export function TemplatePrintDialog({ language, patients, printPatientId, printingTemplate, setPrintPatientId, setPrintingTemplateId, text }: Props) {
  return (
    <>
      {printingTemplate && (
        <OperationalDialog label={`${text.print} ${printingTemplate.name}`} onClose={() => setPrintingTemplateId("")}>
          <div className="progress-modal pharmacy-modal" onClick={(event) => event.stopPropagation()}>
            <div className="progress-modal-header">
              <div>
                <span>{printingTemplate.code}</span>
                <h3>{text.print} {printingTemplate.name}</h3>
              </div>
              <IconButton small onClick={() => setPrintingTemplateId("")} label={text.close}>
                <X size={16} />
              </IconButton>
            </div>
            <div className="staff-form">
              <label>
                {text.patient}
                <select
                  value={printPatientId}
                  onChange={(event) => setPrintPatientId(event.target.value)}
                >
                  <option value="">
                    {language === "vi"
                      ? "Không chọn bệnh nhân - để trống thông tin"
                      : "No patient - leave patient fields blank"}
                  </option>
                  {patients.map((patient) => (
                    <option value={patient.id} key={patient.id}>
                      {patient.name} - {patient.phone ?? "-"}
                    </option>
                  ))}
                </select>
              </label>
            </div>
            <p className="progress-modal-note">
              {language === "vi"
                ? "Nếu không chọn bệnh nhân, vùng họ tên, tuổi, điện thoại, chẩn đoán và địa chỉ sẽ để trống khi in."
                : "If no patient is selected, patient name, age, phone, diagnosis, and address will be left blank on print."}
            </p>
            <div className="progress-modal-actions">
              <Button onClick={() => setPrintingTemplateId("")}>
                {text.cancel}
              </Button>
              <Link
                className="primary-button"
                href={`/pharmacy/template-print/${encodeURIComponent(printingTemplate.id)}${
                  printPatientId ? `?patientId=${encodeURIComponent(printPatientId)}` : ""
                }`}
                target="_blank"
                onClick={() => setPrintingTemplateId("")}
              >
                <Printer size={16} />
                {text.print}
              </Link>
            </div>
          </div>
        </OperationalDialog>
      )}
    </>
  );
}
