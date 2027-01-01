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

export function schedulePresetRange(
  preset: "today" | "this-week" | "last-week" | "this-month" | "last-month",
  today: string,
) {
  const current = dateInputToUtcDate(today);
  const day = current.getUTCDay();
  const mondayOffset = day === 0 ? -6 : 1 - day;
  const thisWeekStart = addUtcDays(current, mondayOffset);
  const thisWeekEnd = addUtcDays(thisWeekStart, 6);
  const thisMonthStart = new Date(Date.UTC(current.getUTCFullYear(), current.getUTCMonth(), 1));
  const thisMonthEnd = new Date(Date.UTC(current.getUTCFullYear(), current.getUTCMonth() + 1, 0));

  if (preset === "today") {
    return { start: today, end: today };
  }

  if (preset === "this-week") {
    return {
      start: utcDateToDateInput(thisWeekStart),
      end: utcDateToDateInput(thisWeekEnd),
    };
  }

  if (preset === "last-week") {
    return {
      start: utcDateToDateInput(addUtcDays(thisWeekStart, -7)),
      end: utcDateToDateInput(addUtcDays(thisWeekEnd, -7)),
    };
  }

  if (preset === "this-month") {
    return {
      start: utcDateToDateInput(thisMonthStart),
      end: utcDateToDateInput(thisMonthEnd),
    };
  }

  return {
    start: utcDateToDateInput(
      new Date(Date.UTC(current.getUTCFullYear(), current.getUTCMonth() - 1, 1)),
    ),
    end: utcDateToDateInput(
      new Date(Date.UTC(current.getUTCFullYear(), current.getUTCMonth(), 0)),
    ),
  };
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
