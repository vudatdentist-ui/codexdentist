"use client";

import { Activity, Building2, CheckCircle2, ClipboardList, Tag, WalletCards } from "lucide-react";
import { useSearchParams } from "next/navigation";
import { useEffect, useMemo, useState } from "react";
import type { InventoryStockGroup } from "./InventoryStockSection";
import { useAppLanguage } from "@/components/AppLanguage";
import { visibleActionNoticeParam } from "@/lib/action-notices";
import type { Clinic } from "@/lib/data";
import type { InventoryWorkspace } from "@/lib/inventory-types";
import { Button } from "@/shared/ui";
import { type InventoryItemRecord, type InventorySectionKey, inventoryGroupForCategory, inventoryGroupSortValue, inventorySectionFromParam, useNoticeText } from "./inventory-shared";
import { getLabels, getInventoryAdvancedLabels } from "./inventory-labels";

export function useInventoryModel({
  inventoryWorkspace,
  visibleClinics,
}: {
  inventoryWorkspace?: InventoryWorkspace | null;
  visibleClinics: Clinic[];
}) {
  const { language } = useAppLanguage();
  const searchParams = useSearchParams();
  const notice = useNoticeText(visibleActionNoticeParam(searchParams.get("notice")));
  const canMutate = inventoryWorkspace?.canMutate ?? false;
  const visibleClinicIds = useMemo(
    () => new Set(visibleClinics.map((clinic) => clinic.id)),
    [visibleClinics],
  );
  const clinics = (inventoryWorkspace?.clinics ?? []).filter((clinic) =>
    visibleClinicIds.has(clinic.id),
  );
  const suppliers = (inventoryWorkspace?.suppliers ?? []).filter((supplier) => supplier.active);
  const itemGroups = (inventoryWorkspace?.itemGroups ?? []).filter((group) => group.active);
  const inventoryTags = (inventoryWorkspace?.tags ?? []).filter((tag) => tag.active);
  const matchesInventoryScope = (clinicId: string | null) =>
    !clinicId || visibleClinicIds.has(clinicId);
  const items = (inventoryWorkspace?.items ?? []).filter((item) =>
    item.active && matchesInventoryScope(item.clinicId),
  );
  const movements = (inventoryWorkspace?.movements ?? []).filter((movement) =>
    matchesInventoryScope(movement.clinicId),
  );
  const lots = (inventoryWorkspace?.lots ?? []).filter((lot) =>
    matchesInventoryScope(lot.clinicId),
  );
  const purchaseOrders = (inventoryWorkspace?.purchaseOrders ?? []).filter((order) =>
    matchesInventoryScope(order.clinicId),
  );
  const equipmentAssets = (inventoryWorkspace?.equipmentAssets ?? []).filter((asset) =>
    asset.status !== "RETIRED" && asset.status !== "LOST" && matchesInventoryScope(asset.clinicId),
  );
  const maintenanceTasks = (inventoryWorkspace?.maintenanceTasks ?? []).filter((task) =>
    matchesInventoryScope(task.clinicId),
  );
  const [inventoryModal, setInventoryModal] = useState<
    | "item"
    | "supplier"
    | "movement"
    | "purchaseOrder"
    | "receive"
    | "editItem"
    | "editEquipment"
    | "itemGroup"
    | "tag"
    | null
  >(null);
  const [inventorySection, setInventorySection] = useState<InventorySectionKey>(() =>
    inventorySectionFromParam(searchParams.get("section")),
  );
  useEffect(() => {
    setInventorySection(inventorySectionFromParam(searchParams.get("section")));
  }, [searchParams]);
  const [editingInventoryItemId, setEditingInventoryItemId] = useState("");
  const [editingEquipmentAssetId, setEditingEquipmentAssetId] = useState("");
  const openPurchaseOrders = purchaseOrders.filter((order) => order.status !== "RECEIVED");
  const lowStock = items.filter((item) => item.minimumStock > 0 && item.onHandQuantity <= item.minimumStock);
  const outOfStock = items.filter((item) => item.minimumStock > 0 && item.onHandQuantity <= 0);
  // Lots already arrive soonest-expiry first; the dates here are display text and must not be sorted.
  const expiringLots = lots
    .filter((lot) => Boolean(lot.expiresAt) && lot.quantityOnHand > 0)
    .slice(0, 8);
  const inventoryValue = items.reduce(
    (total, item) => total + item.onHandQuantity * (item.averageUnitCost ?? 0),
    0,
  );
  const itemCategories = Array.from(
    new Set([...itemGroups.map((group) => group.name), ...items.map((item) => item.category)]),
  ).sort((a, b) => a.localeCompare(b));
  const configuredGroupOrder = new Map(itemGroups.map((group, index) => [group.name, index]));
  const groupedInventory: InventoryStockGroup[] = Array.from(
    items.reduce((groups, item) => {
      const groupName = item.groupName ?? inventoryGroupForCategory(item.category, language);
      const current = groups.get(groupName) ?? [];
      current.push(item);
      groups.set(groupName, current);
      return groups;
    }, new Map<string, InventoryItemRecord[]>()),
  )
    .map(([groupName, groupItems]) => ({ groupItems, groupName }))
    .sort((left, right) => {
      const orderDelta =
        inventoryGroupSortValue(left.groupName, language, configuredGroupOrder) -
        inventoryGroupSortValue(right.groupName, language, configuredGroupOrder);

      return orderDelta || left.groupName.localeCompare(right.groupName);
    });
  const unitOptions = Array.from(new Set(items.map((item) => item.unit))).sort((a, b) =>
    a.localeCompare(b),
  );
  const editingInventoryItem = items.find((item) => item.id === editingInventoryItemId) ?? null;
  const editingEquipmentAsset =
    equipmentAssets.find((asset) => asset.id === editingEquipmentAssetId) ?? null;
  const labels = getLabels(language);
  const inventoryAdvancedLabels = getInventoryAdvancedLabels(language);
  const inventorySectionTabs = [
    { key: "stock", label: labels.stockTab, count: items.length },
    { key: "procurement", label: labels.procurementTab, count: openPurchaseOrders.length },
    { key: "operations", label: labels.operationsTab, count: expiringLots.length },
    { key: "equipment", label: labels.equipmentTab, count: equipmentAssets.length },
    { key: "settings", label: labels.settingsTab, count: itemGroups.length + inventoryTags.length + suppliers.length },
  ] as const;
  const actionButtons = (() => {
    switch (inventorySection) {
      case "procurement":
        return (
          <>
            <Button variant="primary" disabled={!canMutate} onClick={() => setInventoryModal("purchaseOrder")}>
              <WalletCards size={16} />
              {labels.createPo}
            </Button>
            <Button disabled={!canMutate || openPurchaseOrders.length === 0} onClick={() => setInventoryModal("receive")}>
              <CheckCircle2 size={16} />
              {labels.receive}
            </Button>
            <Button disabled={!canMutate} onClick={() => setInventoryModal("supplier")}>
              <Building2 size={16} />
              {labels.addSupplier}
            </Button>
          </>
        );
      case "operations":
        return (
          <Button variant="primary" disabled={!canMutate} onClick={() => setInventoryModal("movement")}>
            <Activity size={16} />
            {labels.movement}
          </Button>
        );
      case "equipment":
        return null;
      case "settings":
        return (
          <>
            <Button variant="primary" disabled={!canMutate} onClick={() => setInventoryModal("itemGroup")}>
              <ClipboardList size={16} />
              {labels.addGroup}
            </Button>
            <Button disabled={!canMutate} onClick={() => setInventoryModal("tag")}>
              <Tag size={16} />
              {labels.addTag}
            </Button>
            <Button disabled={!canMutate} onClick={() => setInventoryModal("supplier")}>
              <Building2 size={16} />
              {labels.addSupplier}
            </Button>
          </>
        );
      case "stock":
      default:
        return (
          <>
            <Button variant="primary" disabled={!canMutate} onClick={() => setInventoryModal("item")}>
              <ClipboardList size={16} />
              {labels.addItem}
            </Button>
            <Button disabled={!canMutate} onClick={() => setInventoryModal("movement")}>
              <Activity size={16} />
              {labels.movement}
            </Button>
          </>
        );
    }
  })();

  return { actionButtons, canMutate, clinics, editingEquipmentAsset, editingInventoryItem, equipmentAssets, expiringLots, groupedInventory, inventoryAdvancedLabels, inventoryModal, inventorySection, inventorySectionTabs, inventoryTags, inventoryValue, inventoryWorkspace, itemCategories, itemGroups, items, labels, language, lots, lowStock, maintenanceTasks, movements, notice, openPurchaseOrders, outOfStock, purchaseOrders, setEditingEquipmentAssetId, setEditingInventoryItemId, setInventoryModal, setInventorySection, suppliers, unitOptions };
}

export type InventoryModel = ReturnType<typeof useInventoryModel>;
