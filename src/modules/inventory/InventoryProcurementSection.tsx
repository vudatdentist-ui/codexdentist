"use client";

import { Building2, WalletCards } from "lucide-react";
import { formatVnd } from "@/lib/data";
import { EmptyState, PanelHeader, RecordTile } from "@/shared/ui";
import { StatusPill, supplierOptionLabel } from "./inventory-shared";
import type { InventoryModel } from "./inventory-model";

type Props = Pick<InventoryModel, "inventoryAdvancedLabels" | "inventorySection" | "labels" | "purchaseOrders" | "suppliers">;

export function InventoryProcurementSection({ inventoryAdvancedLabels, inventorySection, labels, purchaseOrders, suppliers }: Props) {
  return (
    <>
      {inventorySection === "procurement" && (
        <section className="content-grid service-management-grid">
          <section className="panel">
            <PanelHeader icon={Building2} title={labels.supplier} action={`${suppliers.length}`} />
            <div className="record-grid">
              {suppliers.length > 0 ? (
                suppliers.map((supplier) => (
                  <RecordTile
                    key={supplier.id}
                    title={supplierOptionLabel(supplier).replace(" - ", " · ")}
                    value={`${supplier.phone ?? labels.none} · ${supplier.email ?? labels.none}`}
                  />
                ))
              ) : (
                <EmptyState label={labels.empty} />
              )}
            </div>
          </section>

          <section className="panel">
            <PanelHeader icon={WalletCards} title={inventoryAdvancedLabels.purchaseOrder} action={`${purchaseOrders.length}`} />
            <div className="invoice-list">
              {purchaseOrders.length > 0 ? (
                purchaseOrders.slice(0, 10).map((order) => (
                  <div className="invoice-row billing-invoice-row" key={order.id}>
                    <div>
                      <strong>{order.poNo}</strong>
                      <span>
                        {order.supplierName} · {formatVnd(order.totalAmount)}
                      </span>
                      <small>
                        {order.lines
                          .map((line) => `${line.itemCode} ${line.receivedQuantity}/${line.quantity}`)
                          .join(", ")}
                      </small>
                    </div>
                    <StatusPill status={order.status} />
                  </div>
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
