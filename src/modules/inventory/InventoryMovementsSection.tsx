"use client";

import { Activity, ClipboardList } from "lucide-react";
import { EmptyState, PanelHeader, RecordTile } from "@/shared/ui";
import { displayStatus } from "./inventory-shared";
import type { InventoryModel } from "./inventory-model";

type Props = Pick<InventoryModel, "inventoryAdvancedLabels" | "inventorySection" | "labels" | "language" | "lots" | "movements">;

export function InventoryMovementsSection({ inventoryAdvancedLabels, inventorySection, labels, language, lots, movements }: Props) {
  return (
    <>
      {inventorySection === "operations" && (
        <section className="content-grid service-management-grid">
          <section className="panel">
            <PanelHeader icon={Activity} title={labels.movement} action={`${movements.length}`} />
            <div className="record-grid">
              {movements.length > 0 ? (
                movements.slice(0, 12).map((movement) => (
                  <RecordTile
                    key={movement.id}
                    title={`${displayStatus(movement.type, language)} · ${movement.itemName}`}
                    value={`${movement.quantity} · ${movement.performedByName ?? "-"} · ${movement.createdAt}`}
                  />
                ))
              ) : (
                <EmptyState label={labels.empty} />
              )}
            </div>
          </section>

          <section className="panel">
            <PanelHeader icon={ClipboardList} title={inventoryAdvancedLabels.lot} action={`${lots.length}`} />
            <div className="record-grid">
              {lots.length > 0 ? (
                lots.slice(0, 12).map((lot) => (
                  <RecordTile
                    key={lot.id}
                    title={`${lot.itemName} · ${lot.lotNo}`}
                    value={`${lot.quantityOnHand} · ${lot.expiresAt ?? "-"}`}
                  />
                ))
              ) : (
                <EmptyState label={labels.empty} />
              )}
            </div>
          </section>
        </section>
      )}
    </>
  );
}
