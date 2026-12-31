import type { OdontogramData } from "codexdentist-odontogram";

/** One spelling for one meaning: key order and absent values carry no clinical information. */
function canonical(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(canonical);
  if (!value || typeof value !== "object") return value;
  return Object.fromEntries(Object.entries(value).filter(([, item]) => item !== undefined)
    .sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, item]) => [key, canonical(item)]));
}

export function sameOdontogramPart(left: unknown, right: unknown) {
  return JSON.stringify(canonical(left)) === JSON.stringify(canonical(right));
}

/** Whether two charts say the same thing about the mouth, however each was written down. */
export function sameOdontogram(left: OdontogramData, right: OdontogramData) {
  const byId = (data: OdontogramData) => ({ ...data, entries: [...data.entries].sort((a, b) => (a.id < b.id ? -1 : 1)) });
  return sameOdontogramPart(byId(left), byId(right));
}
