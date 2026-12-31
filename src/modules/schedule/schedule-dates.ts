export function vietnamDateInputFromIso(value: string) {
  return new Intl.DateTimeFormat("en-CA", {
    timeZone: "Asia/Ho_Chi_Minh",
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  }).format(new Date(value));
}

export function vietnamTimeInputFromIso(value: string) {
  return new Intl.DateTimeFormat("en-GB", {
    timeZone: "Asia/Ho_Chi_Minh",
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
  }).format(new Date(value));
}

export function currentVietnamDateInput() {
  return new Intl.DateTimeFormat("en-CA", {
    timeZone: "Asia/Ho_Chi_Minh",
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  }).format(new Date());
}

export type RangeKind = "day" | "week" | "month";
/** The day itself, its week from Monday, or its calendar month. */
export function rangeAround(kind: RangeKind, value: string) {
  const date = dateInputToUtcDate(value);
  if (kind === "week") {
    const monday = addUtcDays(date, -((date.getUTCDay() + 6) % 7));
    return { start: utcDateToDateInput(monday), end: utcDateToDateInput(addUtcDays(monday, 6)) };
  }
  if (kind === "month") {
    return { start: utcDateToDateInput(new Date(Date.UTC(date.getUTCFullYear(), date.getUTCMonth(), 1))), end: utcDateToDateInput(new Date(Date.UTC(date.getUTCFullYear(), date.getUTCMonth() + 1, 0))) };
  }
  return { start: value, end: value };
}
/** Which of them a pair of dates is; null for any other stretch of days. */
export function rangeKind(start: string, end: string): RangeKind | null {
  return (["day", "week", "month"] as const).find(kind => { const range = rangeAround(kind, start); return range.start === start && range.end === end; }) ?? null;
}
/** The same kind of range before or after this one. */
export function shiftRange(start: string, end: string, direction: 1 | -1) {
  const kind = rangeKind(start, end);
  if (kind) return rangeAround(kind, shiftDateInput(direction === 1 ? end : start, direction));
  const days = dateInputRange(start, end).length * direction;
  return { start: shiftDateInput(start, days), end: shiftDateInput(end, days) };
}

function dateInputToUtcDate(value: string) {
  const [year, month, day] = value.split("-").map(Number);

  return new Date(Date.UTC(year, month - 1, day));
}

function addUtcDays(date: Date, days: number) {
  return new Date(Date.UTC(date.getUTCFullYear(), date.getUTCMonth(), date.getUTCDate() + days));
}

function utcDateToDateInput(date: Date) {
  return date.toISOString().slice(0, 10);
}

export function shiftDateInput(value: string, days: number) {
  return utcDateToDateInput(addUtcDays(dateInputToUtcDate(value), days));
}

/** Every date from start to end, both included. */
export function dateInputRange(start: string, end: string) {
  const count = (dateInputToUtcDate(end).getTime() - dateInputToUtcDate(start).getTime()) / 86_400_000 + 1;
  return Array.from({ length: Math.max(count, 0) }, (_, index) => shiftDateInput(start, index));
}
