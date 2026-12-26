"use client";

import { CalendarDays } from "lucide-react";
import { InventoryAttentionList, InventoryStockSection } from "./InventoryStockSection";
import { formatVnd } from "@/lib/data";
import { MetricCard, WorkspaceTabs } from "@/shared/ui";
import { InventoryMovementsSection } from "./InventoryMovementsSection";
import { InventoryProcurementSection } from "./InventoryProcurementSection";
import { InventorySettingsSection } from "./InventorySettingsSection";
import { InventoryEquipmentSection } from "./InventoryEquipmentSection";
import { InventoryDialogs } from "./InventoryDialogs";
import { supplierOptionLabel, workspaceMessageText } from "./inventory-shared";
import { useInventoryModel } from "./inventory-model";

export function InventoryPanel(props: Parameters<typeof useInventoryModel>[0]) {
  const model = useInventoryModel(props);
  const { actionButtons, canMutate, expiringLots, groupedInventory, inventoryAdvancedLabels, inventorySection, inventorySectionTabs, inventoryValue, inventoryWorkspace, itemCategories, items, labels, language, lowStock, maintenanceTasks, notice, openPurchaseOrders, outOfStock, setEditingInventoryItemId, setInventoryModal, setInventorySection, suppliers, unitOptions } = model;

  return (
    <section className="view-stack">
      <div className="workspace-actions">

        <div className="service-action-row">
          {actionButtons}
        </div>
      </div>
      {(inventoryWorkspace?.message || notice) && (
        <div className={notice ? "schedule-alert action" : "schedule-alert"}>
          {notice ?? workspaceMessageText(inventoryWorkspace?.message, language)}
        </div>
      )}
      <datalist id="inventory-category-options">
        {itemCategories.map((category) => (
          <option value={category} key={category} />
        ))}
      </datalist>
      <datalist id="inventory-unit-options">
        {unitOptions.map((unit) => (
          <option value={unit} key={unit} />
        ))}
      </datalist>
      <datalist id="inventory-supplier-options">
        {suppliers.map((supplier) => (
          <option value={supplierOptionLabel(supplier)} key={supplier.id} />
        ))}
      </datalist>
      <div className="metric-grid inventory-metric-grid">
        <MetricCard label={labels.item} value={String(items.length)} tone="blue" />
        <MetricCard label={labels.lowStock} value={String(lowStock.length)} tone="teal" />
        <MetricCard label={labels.outOfStock} value={String(outOfStock.length)} tone="amber" />
        <MetricCard label={inventoryAdvancedLabels.purchaseOrder} value={String(openPurchaseOrders.length)} tone="violet" />
        <MetricCard label={labels.maintenance} value={String(maintenanceTasks.length)} tone="teal" />
        <MetricCard label={labels.inventoryValue} value={formatVnd(inventoryValue)} tone="green" />
      </div>
      <WorkspaceTabs className="inventory-section-tabs" role="tablist" aria-label={labels.heading}>
        {inventorySectionTabs.map((tab) => (
          <button
            aria-selected={inventorySection === tab.key}
            className={inventorySection === tab.key ? "active" : ""}
            key={tab.key}
            type="button"
            role="tab"
            onClick={() => setInventorySection(tab.key)}
          >
            {tab.label}
            <span>{tab.count}</span>
          </button>
        ))}
      </WorkspaceTabs>
      {inventorySection === "stock" && (
        <InventoryStockSection
          canMutate={canMutate}
          groups={groupedInventory}
          labels={labels}
          language={language}
          lowStock={lowStock}
          onEdit={(itemId) => {
            setEditingInventoryItemId(itemId);
            setInventoryModal("editItem");
          }}
        />
      )}
      {inventorySection === "operations" && expiringLots.length > 0 ? (
        <InventoryAttentionList
          count={expiringLots.length}
          icon={CalendarDays}
          rows={expiringLots.map((lot) => ({ id: lot.id, name: lot.itemName, detail: `${labels.expiryDate}: ${lot.expiresAt ?? "-"} · ${labels.remaining}: ${lot.quantityOnHand} ${lot.itemUnit}` }))}
          title={labels.expiring}
        />
      ) : null}
      <InventoryMovementsSection {...model} />
      <InventoryProcurementSection {...model} />
      <InventorySettingsSection {...model} />
      <InventoryEquipmentSection {...model} />
      <InventoryDialogs {...model} />
    </section>
  );
}
