"use client";

import { Settings } from "lucide-react";
import { Button, DataTable, EmptyState, PanelHeader } from "@/shared/ui";
import { StatusPill } from "./inventory-shared";
import type { InventoryModel } from "./inventory-model";

type Props = Pick<InventoryModel, "canMutate" | "equipmentAssets" | "inventorySection" | "labels" | "language" | "maintenanceTasks" | "setEditingEquipmentAssetId" | "setInventoryModal">;

export function InventoryEquipmentSection({ canMutate, equipmentAssets, inventorySection, labels, language, maintenanceTasks, setEditingEquipmentAssetId, setInventoryModal }: Props) {
  return (
    <>
      {inventorySection === "equipment" && (
        <section className="content-grid service-management-grid inventory-main-grid">
          <section className="panel">
            <PanelHeader icon={Settings} title={labels.equipment} action={`${equipmentAssets.length}`} />
            <DataTable
              caption={labels.equipment}
              columns={[
                { key: "name", header: labels.equipment, cell: (asset) => <span className="cell-stack"><strong>{asset.name}</strong><small>{[asset.category, asset.serialNo].filter(Boolean).join(" · ")}</small></span> },
                { key: "due", header: labels.nextMaintenance, cell: (asset) => asset.nextMaintenanceAt ?? "-" },
                { key: "status", header: labels.status, cell: (asset) => <StatusPill status={asset.status} /> },
                { key: "edit", header: "", align: "end", cell: (asset) => (
                  <Button
                    compact
                    disabled={!canMutate}
                    onClick={() => {
                      setEditingEquipmentAssetId(asset.id);
                      setInventoryModal("editEquipment");
                    }}
                  >
                    {labels.edit}<span className="visually-hidden"> {asset.name}</span>
                  </Button>
                ) },
              ]}
              empty={labels.empty}
              language={language}
              pageSize={25}
              rowKey={(asset) => asset.id}
              rows={equipmentAssets}
            />
          </section>

          <section className="panel">
            <PanelHeader icon={Settings} title={labels.maintenance} action={`${maintenanceTasks.length}`} />
            <div className="inventory-compact-list">
              {maintenanceTasks.length > 0 ? (
                maintenanceTasks.slice(0, 8).map((task) => (
                  <div className="inventory-alert-row maintenance" key={task.id}>
                    <strong>{task.assetName}</strong>
                    <span>{task.title}</span>
                    <small>{task.dueAt}</small>
                  </div>
                ))
              ) : (
                <EmptyState label={labels.noAlerts} />
              )}
            </div>
          </section>
        </section>
      )}
    </>
  );
}
