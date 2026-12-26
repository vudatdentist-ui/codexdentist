"use client";

import { useState } from "react";
import { useAppLanguage, type Language } from "@/components/AppLanguage";
import type { InventoryWorkspace } from "@/lib/inventory-types";
import { StatusPill as BaseStatusPill } from "@/shared/ui";

export const uiText: Record<Language, { allClinics: string }> = {
  vi: { allClinics: "T\u1ea5t c\u1ea3 chi nh\u00e1nh" },
  en: { allClinics: "All clinics" },
};

export function workspaceMessageText(message: string | null | undefined, language: Language) {
  if (!message || language !== "vi") return message;

  const viMessages: Record<string, string> = {
    "Chưa tải được dữ liệu. Vui lòng thử lại sau.":
      "Chưa tải được dữ liệu. Vui lòng thử lại sau.",
  };

  return viMessages[message] ?? message;
}

export function noticeText(notice: string | null, language: Language) {
  const notices: Record<string, Record<Language, string>> = {
    "inventory-supplier-saved": { vi: "\u0110\u00e3 l\u01b0u nh\u00e0 cung c\u1ea5p.", en: "Supplier saved." },
    "inventory-item-saved": { vi: "\u0110\u00e3 l\u01b0u v\u1eadt t\u01b0.", en: "Inventory item saved." },
    "inventory-movement-recorded": { vi: "\u0110\u00e3 ghi nh\u1eadn bi\u1ebfn \u0111\u1ed9ng kho.", en: "Inventory movement recorded." },
    "inventory-po-created": { vi: "\u0110\u00e3 t\u1ea1o \u0111\u01a1n mua h\u00e0ng.", en: "Purchase order created." },
    "inventory-po-received": { vi: "\u0110\u00e3 nh\u1eadn h\u00e0ng v\u00e0o kho.", en: "Purchase order received into stock." },
    "inventory-equipment-updated": { vi: "\u0110\u00e3 c\u1eadp nh\u1eadt t\u00e0i s\u1ea3n.", en: "Equipment updated." },
    "inventory-group-saved": { vi: "\u0110\u00e3 l\u01b0u nh\u00f3m kho.", en: "Inventory group saved." },
    "inventory-group-disabled": { vi: "\u0110\u00e3 ng\u1eebng d\u00f9ng nh\u00f3m kho.", en: "Inventory group disabled." },
    "inventory-tag-saved": { vi: "\u0110\u00e3 l\u01b0u tag kho.", en: "Inventory tag saved." },
    "inventory-tag-disabled": { vi: "\u0110\u00e3 ng\u1eebng d\u00f9ng tag kho.", en: "Inventory tag disabled." },
    "inventory-supplier-disabled": { vi: "\u0110\u00e3 ng\u1eebng d\u00f9ng nh\u00e0 cung c\u1ea5p.", en: "Supplier disabled." },
    "inventory-denied": { vi: "T\u00e0i kho\u1ea3n n\u00e0y kh\u00f4ng th\u1ec3 thay \u0111\u1ed5i kho.", en: "This role cannot change inventory." },
    "inventory-missing": { vi: "\u0110i\u1ec1n \u0111\u1ee7 tr\u01b0\u1eddng kho b\u1eaft bu\u1ed9c.", en: "Complete the required inventory fields." },
    "inventory-po-missing": { vi: "Ch\u1ecdn nh\u00e0 cung c\u1ea5p, v\u1eadt t\u01b0, s\u1ed1 l\u01b0\u1ee3ng, gi\u00e1 v\u00e0 ng\u00e0y d\u1ef1 ki\u1ebfn.", en: "Select supplier, item, quantity, cost, and expected date." },
    "inventory-item-not-found": { vi: "Kh\u00f4ng t\u00ecm th\u1ea5y v\u1eadt t\u01b0.", en: "The inventory item could not be found." },
    "inventory-negative-stock": { vi: "Bi\u1ebfn \u0111\u1ed9ng kho kh\u00f4ng \u0111\u01b0\u1ee3c l\u00e0m t\u1ed3n kho \u00e2m.", en: "Stock movement cannot reduce on-hand quantity below zero." },
    "inventory-database": { vi: "Chưa lưu được thay đổi. Vui lòng thử lại sau.", en: "The change could not be saved. Please try again." },
  };

  return notice ? notices[notice]?.[language] ?? null : null;
}

export function useNoticeText(notice: string | null) {
  const { language } = useAppLanguage();
  return noticeText(notice, language);
}

export function displayStatus(status: string, language: Language) {
  const viStatus: Record<string, string> = {
    PURCHASE: "Nh\u1eadp mua",
    TRANSFER_IN: "Chuy\u1ec3n v\u00e0o",
    TRANSFER_OUT: "Chuy\u1ec3n ra",
    CONSUMPTION: "Ti\u00eau hao",
    ADJUSTMENT: "\u0110i\u1ec1u ch\u1ec9nh",
    WASTE: "H\u1ee7y hao",
    RETURN: "Tr\u1ea3 h\u00e0ng",
    DRAFT: "Nh\u00e1p",
    ORDERED: "\u0110\u00e3 \u0111\u1eb7t",
    PARTIAL: "M\u1ed9t ph\u1ea7n",
    RECEIVED: "\u0110\u00e3 nh\u1eadn",
    CANCELLED: "\u0110\u00e3 h\u1ee7y",
    ACTIVE: "\u0110ang ho\u1ea1t \u0111\u1ed9ng",
    MAINTENANCE: "\u0110ang b\u1ea3o tr\u00ec",
    RETIRED: "Ng\u1eebng s\u1eed d\u1ee5ng",
    LOST: "Th\u1ea5t l\u1ea1c",
  };

  return language === "vi" ? viStatus[status] ?? status : status;
}

export function StatusPill({ status }: { status: string }) {
  const { language } = useAppLanguage();
  return <BaseStatusPill label={displayStatus(status, language)} status={status} />;
}

export function supplierOptionLabel(supplier: { code: string; name: string }) {
  return supplier.name;
}

export type InventorySectionKey = "stock" | "operations" | "procurement" | "equipment" | "settings";

export type InventoryItemRecord = NonNullable<InventoryWorkspace>["items"][number];

export function inventorySectionFromParam(value: string | null): InventorySectionKey {
  return value === "operations" || value === "procurement" || value === "equipment" || value === "settings"
    ? value
    : "stock";
}

export function normalizedInventoryCategory(value: string) {
  return value
    .toLowerCase()
    .normalize("NFD")
    .replace(/\p{Diacritic}/gu, "");
}

export function inventoryGroupForCategory(category: string, language: Language) {
  const normalized = normalizedInventoryCategory(category);
  const vi = language === "vi";

  if (normalized.includes("noi nha")) return vi ? "Nội nha" : "Endodontics";
  if (normalized.includes("phau thuat") || normalized.includes("implant")) {
    return vi ? "Phẫu thuật & Implant" : "Surgery & implant";
  }
  if (
    normalized.includes("chinh nha") ||
    normalized.includes("phuc hinh") ||
    normalized.includes("lay dau")
  ) {
    return vi ? "Chỉnh nha & phục hình" : "Ortho & prosthetics";
  }
  if (normalized.includes("thuoc") || normalized.includes("gay te")) {
    return vi ? "Thuốc & gây tê" : "Medication & anesthesia";
  }
  if (normalized.includes("vo trung") || normalized.includes("kiem soat nhiem khuan")) {
    return vi ? "Vô trùng & kiểm soát nhiễm khuẩn" : "Sterilization & infection control";
  }
  if (normalized.includes("bao tri") || normalized.includes("ky thuat so")) {
    return vi ? "Thiết bị & công cụ" : "Equipment & tools";
  }
  if (normalized.includes("vat lieu") || normalized.includes("du phong") || normalized.includes("nha chu")) {
    return vi ? "Vật liệu điều trị" : "Treatment materials";
  }

  return vi ? "Vật tư tiêu hao" : "Consumables";
}

export function inventoryGroupSortValue(group: string, language: Language, configuredOrder: Map<string, number>) {
  const configured = configuredOrder.get(group);

  if (configured != null) {
    return configured;
  }

  const order =
    language === "vi"
      ? [
          "Vật tư tiêu hao",
          "Vật liệu điều trị",
          "Nội nha",
          "Phẫu thuật & Implant",
          "Chỉnh nha & phục hình",
          "Thuốc & gây tê",
          "Vô trùng & kiểm soát nhiễm khuẩn",
          "Thiết bị & công cụ",
        ]
      : [
          "Consumables",
          "Treatment materials",
          "Endodontics",
          "Surgery & implant",
          "Ortho & prosthetics",
          "Medication & anesthesia",
          "Sterilization & infection control",
          "Equipment & tools",
        ];

  const index = order.indexOf(group);
  return index >= 0 ? index : order.length;
}

export function InventorySupplierPicker({
  defaultSupplierId = "",
  disabled,
  label,
  placeholder,
  suppliers,
}: {
  defaultSupplierId?: string | null;
  disabled: boolean;
  label: string;
  placeholder: string;
  suppliers: Array<{ id: string; code: string; name: string }>;
}) {
  const defaultSupplier = suppliers.find((supplier) => supplier.id === defaultSupplierId);
  const [typedValue, setTypedValue] = useState(defaultSupplier ? supplierOptionLabel(defaultSupplier) : "");
  const [selectedSupplierId, setSelectedSupplierId] = useState(defaultSupplier?.id ?? "");

  const matchSupplier = (value: string) => {
    const normalizedValue = value.trim().toLowerCase();
    const supplier = suppliers.find(
      (option) =>
        supplierOptionLabel(option).toLowerCase() === normalizedValue ||
        option.name.toLowerCase() === normalizedValue ||
        option.code.toLowerCase() === normalizedValue,
    );

    setSelectedSupplierId(supplier?.id ?? "");
  };

  return (
    <label>
      {label}
      <input name="supplierId" type="hidden" value={selectedSupplierId} readOnly />
      <input name="supplierName" type="hidden" value={typedValue.trim()} readOnly />
      <input
        autoComplete="off"
        disabled={disabled}
        list="inventory-supplier-options"
        onBlur={(event) => matchSupplier(event.target.value)}
        onChange={(event) => {
          setTypedValue(event.target.value);
          matchSupplier(event.target.value);
        }}
        placeholder={placeholder}
        value={typedValue}
      />
    </label>
  );
}
