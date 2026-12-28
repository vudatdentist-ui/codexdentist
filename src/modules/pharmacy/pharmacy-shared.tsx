import { useAppLanguage, type Language } from "@/components/AppLanguage";
import type { Patient } from "@/lib/data";
import type { MedicationCatalogSummary } from "@/lib/pharmacy-types";
import { normalizeSearchText } from "@/shared/search";
import { StatusPill as BaseStatusPill } from "@/shared/ui";

export type PatientSearchRecord = Pick<Patient, "id" | "name" | "phone"> &
  Partial<Pick<Patient, "email" | "patientCode">>;

export function workspaceMessageText(message: string | null | undefined, _language: Language) {
  return message;
}

function noticeText(notice: string | null, language: Language) {
  const notices: Record<string, Record<Language, string>> = {
    "pharmacy-medication-saved": { vi: "Đã lưu thuốc vào thư viện.", en: "Medication catalog item saved." },
    "pharmacy-template-saved": { vi: "Đã lưu mẫu đơn thuốc.", en: "Prescription template saved." },
    "pharmacy-prescription-created": { vi: "Đã tạo đơn thuốc.", en: "Prescription created." },
    "pharmacy-prescription-signed": { vi: "Đã ký đơn thuốc.", en: "Prescription signed." },
    "pharmacy-prescription-printed": { vi: "Đã ghi nhận đơn thuốc đã in.", en: "Prescription marked as printed." },
    "pharmacy-prescription-dispensed": { vi: "Đã ghi nhận phát thuốc.", en: "Prescription dispensed." },
    "pharmacy-prescription-cancelled": { vi: "Đã hủy đơn thuốc.", en: "Prescription cancelled." },
    "pharmacy-prescription-unsigned": { vi: "Cần ký đơn thuốc trước khi ghi nhận đã in.", en: "Sign the prescription before marking it printed." },
    "pharmacy-prescription-not-draft": { vi: "Chỉ đơn thuốc nháp mới được ký.", en: "Only draft prescriptions can be signed." },
    "pharmacy-denied": { vi: "Vai trò này không thể sửa đơn thuốc.", en: "This role cannot change prescriptions." },
    "pharmacy-missing": { vi: "Cần điền đủ thông tin đơn thuốc bắt buộc.", en: "Complete the required pharmacy fields." },
    "pharmacy-patient-missing": { vi: "Cần chọn bệnh nhân hợp lệ cho đơn thuốc.", en: "Select a valid patient for this prescription." },
    "pharmacy-item-missing": { vi: "Cần có ít nhất một thuốc trong đơn.", en: "Add at least one medication item." },
    "pharmacy-item-invalid": { vi: "Mỗi dòng thuốc cần có tên thuốc và cách dùng rõ ràng.", en: "Every medication row needs a drug and clear directions." },
    "pharmacy-allergy-conflict": { vi: "Đơn có thuốc trùng với cảnh báo dị ứng của bệnh nhân. Lập lại đơn với thuốc khác, hoặc ghi lý do vẫn kê.", en: "A medicine conflicts with the patient's medical alerts. Write a new prescription with another medicine, or give a reason." },
    "pharmacy-item-duplicate": { vi: "Cần bỏ dòng thuốc bị trùng trước khi lưu.", en: "Remove duplicate medication rows before saving." },
    "pharmacy-prescription-missing": { vi: "Không tìm thấy đơn thuốc.", en: "The prescription could not be found." },
    "pharmacy-database": { vi: "Chưa lưu được thay đổi. Vui lòng thử lại sau.", en: "The change could not be saved. Please try again." },
  };

  return notice ? notices[notice]?.[language] ?? null : null;
}

export function useNoticeText(notice: string | null) {
  const { language } = useAppLanguage();
  return noticeText(notice, language);
}

function displayStatus(status: string, language: Language) {
  const viStatus: Record<string, string> = {
    DRAFT: "Nháp",
    SIGNED: "Đã ký",
    PRINTED: "Đã in",
    VOIDED: "Đã hủy",
  };

  return language === "vi" ? viStatus[status] ?? status : status;
}

export function StatusPill({ status }: { status: string }) {
  const { language } = useAppLanguage();
  return <BaseStatusPill label={displayStatus(status, language)} status={status} />;
}

export function mergePharmacyDirections(sig: string, instructions: string | null) {
  const cleanSig = sig.trim();
  const cleanInstructions = instructions?.trim() ?? "";

  if (!cleanInstructions) {
    return cleanSig;
  }

  if (normalizeSearchText(cleanSig) === normalizeSearchText(cleanInstructions)) {
    return cleanSig;
  }

  return `${cleanSig}\n${cleanInstructions}`;
}

export function pharmacyMedicationGroupName(
  medication: {
    code: string;
    genericName: string;
    form: string | null;
  },
  language: Language,
) {
  const text = `${medication.code} ${medication.genericName} ${medication.form ?? ""}`.toLowerCase();
  const vi = language === "vi";

  if (/amox|augmentin|clavulan|metro|clinda|cepha|azith|spira|rodogyl/.test(text)) {
    return vi ? "Kháng sinh" : "Antibiotics";
  }

  if (/para|ibuprofen|diclo|celecox|alaxan|pain|nsaid/.test(text)) {
    return vi ? "Chống viêm và giảm đau" : "Anti-inflammatory and analgesics";
  }

  if (/chlorhex|povidone|betadine|mouth|súc/.test(text)) {
    return vi ? "Nước súc miệng và sát khuẩn" : "Mouthwash and antiseptics";
  }

  if (/omep|gastro|dạ dày/.test(text)) {
    return vi ? "Bảo vệ dạ dày và hỗ trợ" : "Gastric protection and support";
  }

  if (/tranex|transamin|bleed|máu/.test(text)) {
    return vi ? "Cầm máu" : "Hemostasis";
  }

  return vi ? "Khác" : "Other";
}

export type PharmacyPrescriptionRow = {
  id: string;
  medicationId: string;
  medicationQuery: string;
  drugName: string;
  dose: string;
  route: string;
  frequency: string;
  sig: string;
  quantity: string;
  durationDays: string;
  instructions: string;
};

export function createPharmacyPrescriptionRow(): PharmacyPrescriptionRow {
  return {
    id: `rx-row-${Date.now()}-${Math.random().toString(36).slice(2)}`,
    medicationId: "",
    medicationQuery: "",
    drugName: "",
    dose: "",
    route: "",
    frequency: "",
    sig: "",
    quantity: "",
    durationDays: "",
    instructions: "",
  };
}

export function pharmacyMedicationIndication(
  medication: MedicationCatalogSummary,
  language: Language,
) {
  const group = pharmacyMedicationGroupName(medication, language);
  const vi = language === "vi";

  if (/giảm đau|pain|NSAID|Paracetamol/i.test(group)) {
    return vi
      ? "Đau răng, đau sau thủ thuật, sốt hoặc đau nhẹ đến vừa theo đánh giá của bác sĩ."
      : "Dental pain, post-procedure pain, fever, or mild to moderate pain as assessed by the clinician.";
  }

  if (/kháng sinh|antibiotic/i.test(group)) {
    return vi
      ? "Nhiễm trùng răng miệng có chỉ định kháng sinh, áp xe, nhiễm trùng lan tỏa hoặc dự phòng theo phác đồ."
      : "Dental infection with antibiotic indication, abscess, spreading infection, or protocol-based prophylaxis.";
  }

  if (/súc miệng|sát khuẩn|mouthwash|antiseptic/i.test(group)) {
    return vi
      ? "Hỗ trợ kiểm soát mảng bám, viêm nướu, chăm sóc sau thủ thuật hoặc sát khuẩn khoang miệng."
      : "Adjunct plaque control, gingivitis support, post-procedure care, or oral antisepsis.";
  }

  if (/dạ dày|gastric/i.test(group)) {
    return vi
      ? "Hỗ trợ bảo vệ dạ dày khi bác sĩ đánh giá có nguy cơ với thuốc giảm đau/kháng viêm."
      : "Gastric protection support when anti-inflammatory/pain medicine risk is assessed.";
  }

  if (/cầm máu|hemostasis/i.test(group)) {
    return vi
      ? "Hỗ trợ kiểm soát chảy máu khi có chỉ định và đã đánh giá nguy cơ huyết khối."
      : "Bleeding control support when indicated and thrombotic risk has been assessed.";
  }

  return vi ? "Theo chỉ định lâm sàng." : "As clinically indicated.";
}

export function pharmacyMedicationDispenseHint(medication: MedicationCatalogSummary) {
  const code = medication.code.toUpperCase();

  if (code.includes("CHX") || code.includes("POVI")) {
    return "1 chai";
  }

  if (code.includes("AUG") || code.includes("METRO") || code.includes("AMOX")) {
    return "21 viên";
  }

  if (code.includes("IBU") || code.includes("DICLO") || code.includes("PARA-IBU")) {
    return "9 viên";
  }

  if (code.includes("PARA")) {
    return "12 viên";
  }

  return medication.form?.toLowerCase().includes("nước") ? "1 chai" : "Theo đơn";
}

export function pharmacyMedicationNotes(
  medication: MedicationCatalogSummary,
  language: Language,
) {
  const vi = language === "vi";
  const notes = [
    medication.defaultDose
      ? vi
        ? `Liều thường dùng: ${medication.defaultDose}.`
        : `Usual dose: ${medication.defaultDose}.`
      : null,
    medication.frequency
      ? vi
        ? `Tần suất gợi ý: ${medication.frequency}.`
        : `Suggested frequency: ${medication.frequency}.`
      : null,
    vi
      ? "Điều chỉnh theo tuổi, cân nặng, bệnh nền, dị ứng và thuốc đang dùng."
      : "Adjust for age, weight, comorbidities, allergies, and current medicines.",
  ];

  return notes.filter(Boolean);
}

export function pharmacyMedicationInteractions(
  medication: MedicationCatalogSummary,
  language: Language,
) {
  const text = normalizeSearchText(
    `${medication.genericName} ${medication.brandName ?? ""} ${medication.warnings.join(" ")}`,
  );
  const vi = language === "vi";

  if (/ibuprofen|diclofenac|celecoxib|nsaid|kháng viêm/.test(text)) {
    return vi
      ? "Thận trọng khi dùng cùng thuốc chống đông, corticosteroid, NSAID khác, bệnh dạ dày/thận."
      : "Use caution with anticoagulants, corticosteroids, other NSAIDs, gastric or kidney disease.";
  }

  if (/metronidazole|rodogyl/.test(text)) {
    return vi
      ? "Tránh rượu; kiểm tra tương tác với thuốc chống đông và thuốc chuyển hóa qua gan."
      : "Avoid alcohol; check anticoagulants and hepatic-metabolism interactions.";
  }

  if (/azithromycin|zithromax/.test(text)) {
    return vi
      ? "Thận trọng thuốc kéo dài QT và bệnh gan."
      : "Use caution with QT-prolonging drugs and liver disease.";
  }

  if (/paracetamol|acetaminophen/.test(text)) {
    return vi
      ? "Không phối hợp nhiều thuốc cùng chứa paracetamol; thận trọng bệnh gan/rượu."
      : "Avoid duplicate paracetamol products; use caution with liver disease/alcohol.";
  }

  if (/amoxicillin|augmentin|cephalexin|clindamycin/.test(text)) {
    return vi
      ? "Kiểm tra dị ứng kháng sinh; hỏi thuốc đang dùng và tiền sử tiêu chảy do kháng sinh."
      : "Check antibiotic allergy; review current medicines and antibiotic-associated diarrhea history.";
  }

  return vi ? "Kiểm tra thuốc đang dùng trước khi kê." : "Review current medicines before prescribing.";
}

export function pharmacyMedicationSideEffects(
  medication: MedicationCatalogSummary,
  language: Language,
) {
  const text = normalizeSearchText(`${medication.genericName} ${medication.brandName ?? ""}`);
  const vi = language === "vi";

  if (/chlorhexidine|povidone/.test(text)) {
    return vi
      ? "Kích ứng niêm mạc, thay đổi vị giác hoặc đổi màu răng/lưỡi tạm thời."
      : "Mucosal irritation, taste disturbance, or temporary tooth/tongue staining.";
  }

  if (/ibuprofen|diclofenac|celecoxib/.test(text)) {
    return vi
      ? "Đau dạ dày, buồn nôn, phù, tăng nguy cơ chảy máu hoặc ảnh hưởng thận ở người nguy cơ."
      : "Gastric pain, nausea, edema, bleeding risk, or kidney effects in at-risk patients.";
  }

  if (/paracetamol/.test(text)) {
    return vi
      ? "Buồn nôn, dị ứng hiếm gặp; quá liều có nguy cơ độc gan."
      : "Nausea, rare allergy; overdose may cause liver toxicity.";
  }

  if (/amoxicillin|augmentin|metronidazole|azithromycin|clindamycin|cephalexin|rodogyl/.test(text)) {
    return vi
      ? "Rối loạn tiêu hóa, dị ứng, phát ban; một số thuốc có thể gây tiêu chảy hoặc vị kim loại."
      : "GI upset, allergy, rash; some medicines may cause diarrhea or metallic taste.";
  }

  return vi ? "Theo dõi bất thường và ngừng thuốc nếu có phản ứng nghiêm trọng." : "Monitor adverse effects and stop if serious reactions occur.";
}
