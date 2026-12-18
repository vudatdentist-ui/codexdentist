import { runFormAction } from "../api";

export async function createInventorySupplierAction(formData: FormData) {
  await runFormAction("/actions/inventory/createInventorySupplierAction", formData, {
    basePath: "/inventory",
    successNotice: "inventory-supplier-created",
    errorNotice: "inventory-database",
  });
}

export async function createInventoryItemGroupAction(formData: FormData) {
  await runFormAction("/actions/inventory/createInventoryItemGroupAction", formData, {
    basePath: "/inventory",
    successNotice: "inventory-group-created",
    errorNotice: "inventory-database",
  });
}

export async function createInventoryTagAction(formData: FormData) {
  await runFormAction("/actions/inventory/createInventoryTagAction", formData, {
    basePath: "/inventory",
    successNotice: "inventory-tag-created",
    errorNotice: "inventory-database",
  });
}

export async function deactivateInventoryItemGroupAction(formData: FormData) {
  await runFormAction("/actions/inventory/deactivateInventoryItemGroupAction", formData, {
    basePath: "/inventory",
    successNotice: "inventory-group-deactivated",
    errorNotice: "inventory-database",
  });
}

export async function deactivateInventoryTagAction(formData: FormData) {
  await runFormAction("/actions/inventory/deactivateInventoryTagAction", formData, {
    basePath: "/inventory",
    successNotice: "inventory-tag-deactivated",
    errorNotice: "inventory-database",
  });
}

export async function deactivateInventorySupplierAction(formData: FormData) {
  await runFormAction("/actions/inventory/deactivateInventorySupplierAction", formData, {
    basePath: "/inventory",
    successNotice: "inventory-supplier-deactivated",
    errorNotice: "inventory-database",
  });
}

export async function createInventoryItemAction(formData: FormData) {
  await runFormAction("/actions/inventory/createInventoryItemAction", formData, {
    arrayFields: ["tagIds"],
    basePath: "/inventory",
    successNotice: "inventory-item-created",
    errorNotice: "inventory-database",
  });
}

export async function updateInventoryItemAction(formData: FormData) {
  await runFormAction("/actions/inventory/updateInventoryItemAction", formData, {
    arrayFields: ["tagIds"],
    basePath: "/inventory",
    successNotice: "inventory-item-updated",
    errorNotice: "inventory-database",
  });
}

export async function updateEquipmentAssetAction(formData: FormData) {
  await runFormAction("/actions/inventory/updateEquipmentAssetAction", formData, {
    basePath: "/inventory",
    successNotice: "inventory-equipment-updated",
    errorNotice: "inventory-database",
  });
}

export async function recordInventoryMovementAction(formData: FormData) {
  await runFormAction("/actions/inventory/recordInventoryMovementAction", formData, {
    basePath: "/inventory",
    successNotice: "inventory-movement-recorded",
    errorNotice: "inventory-database",
  });
}

export async function createPurchaseOrderAction(formData: FormData) {
  await runFormAction("/actions/inventory/createPurchaseOrderAction", formData, {
    basePath: "/inventory",
    successNotice: "inventory-po-created",
    errorNotice: "inventory-database",
  });
}

export async function receivePurchaseOrderAction(formData: FormData) {
  await runFormAction("/actions/inventory/receivePurchaseOrderAction", formData, {
    basePath: "/inventory",
    successNotice: "inventory-po-received",
    errorNotice: "inventory-database",
  });
}
