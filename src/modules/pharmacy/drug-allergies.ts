import knowledge from "../../../contracts/drug-classes.json";
import type { Language } from "@/components/AppLanguage";
import type { MedicationCatalogSummary } from "@/lib/pharmacy-types";
import { normalizeSearchText } from "@/shared/search";

export type AllergyConflict = { alert: string; drug: string; because: string };

/** Medicines that share a name or a class with a medical alert. The server applies the same list
 * when the prescription is saved; this one warns while the medicine is being chosen. */
export function allergyConflicts(
  alerts: string[],
  rows: Array<{ medicationId: string; drugName: string }>,
  medications: Pick<MedicationCatalogSummary, "id" | "genericName" | "brandName">[],
  language: Language,
): AllergyConflict[] {
  const found: AllergyConflict[] = [];
  for (const alert of alerts) {
    const told = normalizeSearchText(alert);
    if (knowledge.noAllergy.some((start) => told.startsWith(start))) continue;
    for (const row of rows) {
      if (!row.drugName.trim()) continue;
      const medication = medications.find((item) => item.id === row.medicationId);
      const name = normalizeSearchText([row.drugName, medication?.genericName, medication?.brandName].filter(Boolean).join(" "));
      const sameClass = knowledge.classes.find((group) =>
        group.words.some((word) => told.includes(word)) && group.words.some((word) => name.includes(word)));
      const named = name.split(/[^a-z]+/).some((word) =>
        word.length >= 5 && told.includes(word) && !knowledge.ignoredWords.includes(word));
      if (sameClass || named) {
        found.push({ alert, drug: row.drugName, because: sameClass ? sameClass[language] : row.drugName });
      }
    }
  }
  return found;
}
