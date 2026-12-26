"use client";

import { createContext, useContext } from "react";
import type { UiText } from "@/components/suite-copy";

export type Language = "vi" | "en";

export const LanguageContext = createContext<{
  language: Language;
  t: UiText;
}>({
  language: "vi",
  t: {} as UiText,
});

export function useAppLanguage() {
  return useContext(LanguageContext);
}
