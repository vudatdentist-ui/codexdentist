import { runFormAction } from "../api";

/** What the person is told when an action is refused rather than broken. */
const refused = {
  400: "inventory-missing",
  403: "inventory-denied",
  404: "inventory-item-not-found",
};

export async function createInventorySupplierAction(formData: FormData) {
  await runFormAction("/actions/inventory/createInventorySupplierAction", formData, {
    basePath: "/inventory",
    successNotice: "inventory-supplier-saved",
    errorNotice: "inventory-database",
    statusNotices: refused,
  });
}

export async function createInventoryItemGroupAction(formData: FormData) {
  await runFormAction("/actions/inventory/createInventoryItemGroupAction", formData, {
    basePath: "/inventory",
    successNotice: "inventory-group-saved",
    errorNotice: "inventory-database",
    statusNotices: refused,
  });
}

export async function createInventoryTagAction(formData: FormData) {
  await runFormAction("/actions/inventory/createInventoryTagAction", formData, {
    basePath: "/inventory",
    successNotice: "inventory-tag-saved",
    errorNotice: "inventory-database",
    statusNotices: refused,
  });
}

export async function deactivateInventoryItemGroupAction(formData: FormData) {
  await runFormAction("/actions/inventory/deactivateInventoryItemGroupAction", formData, {
    basePath: "/inventory",
    successNotice: "inventory-group-disabled",
    errorNotice: "inventory-database",
    statusNotices: refused,
  });
}

export async function deactivateInventoryTagAction(formData: FormData) {
  await runFormAction("/actions/inventory/deactivateInventoryTagAction", formData, {
    basePath: "/inventory",
    successNotice: "inventory-tag-disabled",
    errorNotice: "inventory-database",
    statusNotices: refused,
  });
}

export async function deactivateInventorySupplierAction(formData: FormData) {
  await runFormAction("/actions/inventory/deactivateInventorySupplierAction", formData, {
    basePath: "/inventory",
    successNotice: "inventory-supplier-disabled",
    errorNotice: "inventory-database",
    statusNotices: refused,
  });
}

export async function createInventoryItemAction(formData: FormData) {
  await runFormAction("/actions/inventory/createInventoryItemAction", formData, {
    arrayFields: ["tagIds"],
    basePath: "/inventory",
    successNotice: "inventory-item-saved",
    errorNotice: "inventory-database",
    statusNotices: refused,
  });
}

export async function updateInventoryItemAction(formData: FormData) {
  await runFormAction("/actions/inventory/updateInventoryItemAction", formData, {
    arrayFields: ["tagIds"],
    basePath: "/inventory",
    successNotice: "inventory-item-saved",
    errorNotice: "inventory-database",
    statusNotices: refused,
  });
}

export async function updateEquipmentAssetAction(formData: FormData) {
  await runFormAction("/actions/inventory/updateEquipmentAssetAction", formData, {
    basePath: "/inventory",
    successNotice: "inventory-equipment-updated",
    errorNotice: "inventory-database",
    statusNotices: refused,
  });
}

export async function recordInventoryMovementAction(formData: FormData) {
  await runFormAction("/actions/inventory/recordInventoryMovementAction", formData, {
    basePath: "/inventory",
    successNotice: "inventory-movement-recorded",
    errorNotice: "inventory-database",
    statusNotices: { ...refused, 409: "inventory-negative-stock" },
  });
}

export async function createPurchaseOrderAction(formData: FormData) {
  await runFormAction("/actions/inventory/createPurchaseOrderAction", formData, {
    basePath: "/inventory",
    successNotice: "inventory-po-created",
    errorNotice: "inventory-database",
    statusNotices: { ...refused, 400: "inventory-po-missing" },
  });
}

export async function receivePurchaseOrderAction(formData: FormData) {
  await runFormAction("/actions/inventory/receivePurchaseOrderAction", formData, {
    basePath: "/inventory",
    successNotice: "inventory-po-received",
    errorNotice: "inventory-database",
    statusNotices: refused,
  });
}
