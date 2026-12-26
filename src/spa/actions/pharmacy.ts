import { formDataToPayload, runFormAction } from "../api";

function parseOptInt(raw: FormDataEntryValue | null | undefined): number | null {
  const n = Number.parseInt(String(raw ?? "").trim(), 10);
  return Number.isFinite(n) && n >= 0 ? n : null;
}

function optStr(raw: FormDataEntryValue | null | undefined): string | null {
  const s = String(raw ?? "").trim();
  return s || null;
}

function buildPrescriptionItems(formData: FormData) {
  const medicationIds = formData.getAll("medicationId");
  const drugNames = formData.getAll("drugName");
  const strengths = formData.getAll("strength");
  const sigs = formData.getAll("sig");
  const doses = formData.getAll("dose");
  const routes = formData.getAll("route");
  const frequencies = formData.getAll("frequency");
  const quantities = formData.getAll("quantity");
  const refills = formData.getAll("refills");
  const durationDays = formData.getAll("durationDays");
  const instructions = formData.getAll("itemInstructions");

  const count = Math.max(
    medicationIds.length,
    drugNames.length,
    sigs.length,
    doses.length,
    routes.length,
    frequencies.length,
  );

  const items: Array<Record<string, unknown>> = [];
  for (let i = 0; i < count; i += 1) {
    const medicationId = optStr(medicationIds[i]);
    const drugName = optStr(drugNames[i]);
    const sig = optStr(sigs[i]);
    const dose = optStr(doses[i]);
    const route = optStr(routes[i]);
    const frequency = optStr(frequencies[i]);
    const quantity = optStr(quantities[i]);
    const itemInstructions = optStr(instructions[i]);
    const duration = parseOptInt(durationDays[i]);

    if (!medicationId && !drugName && !sig && !dose && !route && !frequency && !quantity && !itemInstructions) {
      continue;
    }

    const composedSig =
      sig ||
      [[route, dose, frequency].filter(Boolean).join(" - "), duration ? `${duration} ngày` : ""]
        .filter(Boolean)
        .join(" / ");

    items.push({
      medicationId,
      drugName,
      strength: optStr(strengths[i]),
      sig: composedSig || undefined,
      dose,
      route,
      frequency,
      quantity,
      refills: parseOptInt(refills[i]) ?? 0,
      durationDays: duration,
      instructions: itemInstructions,
    });
  }

  return items;
}

/** What the person is told when an action is refused rather than broken. */
const refused = {
  400: "pharmacy-missing",
  403: "pharmacy-denied",
  404: "pharmacy-prescription-missing",
};

export async function createMedicationAction(formData: FormData) {
  await runFormAction("/actions/pharmacy/createMedicationAction", formData, {
    successNotice: "pharmacy-medication-saved",
    errorNotice: "pharmacy-database",
    statusNotices: refused,
  });
}

export async function createPrescriptionTemplateAction(formData: FormData) {
  await runFormAction("/actions/pharmacy/createPrescriptionTemplateAction", formData, {
    buildPayload: (fd) => ({
      code: String(fd.get("code") ?? ""),
      name: String(fd.get("name") ?? ""),
      diagnosis: optStr(fd.get("diagnosis")),
      instructions: optStr(fd.get("instructions")),
      items: buildPrescriptionItems(fd),
    }),
    successNotice: "pharmacy-template-saved",
    errorNotice: "pharmacy-database",
    statusNotices: refused,
  });
}

export async function createPrescriptionAction(formData: FormData) {
  await runFormAction("/actions/pharmacy/createPrescriptionAction", formData, {
    buildPayload: (fd) => ({
      ...formDataToPayload(fd),
      items: buildPrescriptionItems(fd),
    }),
    successNotice: "pharmacy-prescription-created",
    errorNotice: "pharmacy-database",
    statusNotices: { ...refused, 404: "pharmacy-patient-missing", 409: "pharmacy-item-duplicate" },
  });
}

export async function signPrescriptionAction(formData: FormData) {
  await runFormAction("/actions/pharmacy/signPrescriptionAction", formData, {
    successNotice: "pharmacy-prescription-signed",
    errorNotice: "pharmacy-database",
    statusNotices: { ...refused, 409: "pharmacy-prescription-not-draft" },
  });
}

export async function markPrescriptionPrintedAction(formData: FormData) {
  await runFormAction("/actions/pharmacy/markPrescriptionPrintedAction", formData, {
    successNotice: "pharmacy-prescription-printed",
    errorNotice: "pharmacy-database",
    statusNotices: { ...refused, 409: "pharmacy-prescription-unsigned" },
  });
}

export async function dispensePrescriptionAction(formData: FormData) {
  await runFormAction("/actions/pharmacy/dispensePrescriptionAction", formData, {
    successNotice: "pharmacy-prescription-dispensed",
    errorNotice: "pharmacy-database",
    statusNotices: refused,
  });
}

export async function cancelPrescriptionAction(formData: FormData) {
  await runFormAction("/actions/pharmacy/cancelPrescriptionAction", formData, {
    successNotice: "pharmacy-prescription-cancelled",
    errorNotice: "pharmacy-database",
    statusNotices: refused,
  });
}
