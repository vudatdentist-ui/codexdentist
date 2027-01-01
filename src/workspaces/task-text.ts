import type { StoryLanguage } from "./workspace-story";

const titles: ReadonlyArray<readonly [RegExp, string]> = [
  [/^Overdue (.+)$/, "$1 quá hạn"],
  [/^Low stock: (.+)$/, "Sắp hết $1"],
  [/^Leave request: (.+)$/, "$1 xin nghỉ"],
  [/^Appointment request: (.+)$/, "$1 chờ xác nhận hẹn"],
];

/** The server names its own tasks in English; people who work in Vietnamese read them in Vietnamese. */
export function taskTitle(title: string, language: StoryLanguage) {
  if (language !== "vi") return title;
  const match = titles.find(([pattern]) => pattern.test(title));
  return match ? title.replace(match[0], match[1]) : title;
}
