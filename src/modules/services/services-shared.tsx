"use client";

import { useAppLanguage, type Language } from "@/components/AppLanguage";
import type { ServicesWorkspace } from "@/lib/services-types";
import { StatusPill as BaseStatusPill } from "@/shared/ui";

export function workspaceMessageText(message: string | null | undefined, _language: Language) {
  return message;
}

export function noticeText(notice: string | null, language: Language) {
  const notices: Record<string, Record<Language, string>> = {
    "services-service-saved": { vi: "\u0110\u00e3 l\u01b0u d\u1ecbch v\u1ee5.", en: "Service saved." },
    "services-policy-saved": { vi: "\u0110\u00e3 l\u01b0u ch\u00ednh s\u00e1ch l\u01b0\u01a1ng.", en: "Pay policy saved." },
    "services-policy-deleted": { vi: "\u0110\u00e3 x\u00f3a ho\u1eb7c ng\u01b0ng ch\u00ednh s\u00e1ch l\u01b0\u01a1ng.", en: "Pay policy deleted or retired." },
    "services-deleted": { vi: "Đã xóa hoặc ngừng sử dụng dịch vụ.", en: "Service deleted or retired." },
    "services-step-saved": { vi: "\u0110\u00e3 l\u01b0u b\u01b0\u1edbc d\u1ecbch v\u1ee5.", en: "Service step saved." },
    "services-material-saved": { vi: "\u0110\u00e3 l\u01b0u \u0111\u1ecbnh m\u1ee9c v\u1eadt t\u01b0.", en: "Service material saved." },
    "services-denied": { vi: "T\u00e0i kho\u1ea3n n\u00e0y kh\u00f4ng th\u1ec3 thay \u0111\u1ed5i d\u1ecbch v\u1ee5.", en: "This role cannot change services." },
    "services-missing": { vi: "\u0110i\u1ec1n \u0111\u1ee7 tr\u01b0\u1eddng d\u1ecbch v\u1ee5 b\u1eaft bu\u1ed9c.", en: "Complete the required service fields." },
    "services-not-found": { vi: "Kh\u00f4ng t\u00ecm th\u1ea5y d\u1ecbch v\u1ee5 ho\u1eb7c ch\u00ednh s\u00e1ch.", en: "The service or policy could not be found." },
    "services-database": { vi: "Chưa lưu được thay đổi. Vui lòng thử lại sau.", en: "The change could not be saved. Please try again." },
  };

  return notice ? notices[notice]?.[language] ?? null : null;
}

export function useNoticeText(notice: string | null) {
  const { language } = useAppLanguage();

  return noticeText(notice, language);
}

export function displayStatus(status: string, language: Language) {
  const viStatus: Record<string, string> = {
    ACTIVE: "\u0110ang ho\u1ea1t \u0111\u1ed9ng",
    DRAFT: "Nh\u00e1p",
    RETIRED: "Ng\u1eebng s\u1eed d\u1ee5ng",
  };

  return language === "vi" ? viStatus[status] ?? status : status;
}

export function StatusPill({ status }: { status: string }) {
  const { language } = useAppLanguage();

  return <BaseStatusPill label={displayStatus(status, language)} status={status} />;
}

export const defaultServicePolicyDraftShares = {
  consultant: 20,
  operator: 50,
  clinicalSupport: 30,
  assistantPrimary: 70,
  assistantSecondary: 30,
};

export type ServicePolicyDraftShareKey = keyof typeof defaultServicePolicyDraftShares;

export function servicePolicyShareWarning(
  policy: ServicesWorkspace["policies"][number],
  language: Language,
) {
  const doctorShares =
    policy.consultantSharePercent +
    policy.operatorSharePercent +
    policy.clinicalSupportSharePercent;
  const assistantShares =
    policy.assistantPrimarySharePercent + policy.assistantSecondarySharePercent;

  return servicePolicyShareTotalsWarning(doctorShares, assistantShares, language);
}

export function servicePolicyShareTotalsWarning(
  doctorShares: number,
  assistantShares: number,
  language: Language,
) {
  const warnings: string[] = [];

  if (doctorShares > 100) {
    warnings.push(
      language === "vi"
        ? `Tổng chia pool bác sĩ đang là ${doctorShares}%, vượt 100%.`
        : `Doctor pool shares total ${doctorShares}%, above 100%.`,
    );
  }

  if (assistantShares > 100) {
    warnings.push(
      language === "vi"
        ? `Tổng chia pool phụ tá đang là ${assistantShares}%, vượt 100%.`
        : `Assistant pool shares total ${assistantShares}%, above 100%.`,
    );
  }

  return warnings.join(" ");
}
