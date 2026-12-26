"use client";

import { Building2, ClipboardList, Tag } from "lucide-react";
import { deactivateInventoryItemGroupAction, deactivateInventorySupplierAction, deactivateInventoryTagAction } from "@/app/(app)/inventory/actions";
import { EmptyState, PanelHeader } from "@/shared/ui";
import { supplierOptionLabel } from "./inventory-shared";
import type { InventoryModel } from "./inventory-model";

type Props = Pick<InventoryModel, "canMutate" | "inventorySection" | "inventoryTags" | "itemGroups" | "labels" | "suppliers">;

export function InventorySettingsSection({ canMutate, inventorySection, inventoryTags, itemGroups, labels, suppliers }: Props) {
  return (
    <>
      {inventorySection === "settings" && (
        <section className="content-grid service-management-grid inventory-settings-grid">
          <section className="panel">
            <PanelHeader icon={ClipboardList} title={labels.group} action={`${itemGroups.length}`} />
            <div className="inventory-settings-list">
              {itemGroups.length > 0 ? (
                itemGroups.map((group) => (
                  <article className="inventory-settings-card" key={group.id}>
                    <div>
                      <strong>{group.name}</strong>
                    </div>
                    <form action={deactivateInventoryItemGroupAction}>
                      <input name="groupId" type="hidden" value={group.id} />
                      <button className="inventory-edit-button" type="submit" disabled={!canMutate}>
                        {labels.disable}
                      </button>
                    </form>
                  </article>
                ))
              ) : (
                <EmptyState label={labels.empty} />
              )}
            </div>
          </section>

          <section className="panel">
            <PanelHeader icon={Tag} title={labels.tags} action={`${inventoryTags.length}`} />
            <div className="inventory-settings-list">
              {inventoryTags.length > 0 ? (
                inventoryTags.map((tag) => (
                  <article className="inventory-settings-card" key={tag.id}>
                    <div>
                      <strong>
                        <span className="inventory-tag-dot" style={{ background: tag.color ?? "#64748b" }} />
                        {tag.name}
                      </strong>
                    </div>
                    <form action={deactivateInventoryTagAction}>
                      <input name="tagId" type="hidden" value={tag.id} />
                      <button className="inventory-edit-button" type="submit" disabled={!canMutate}>
                        {labels.disable}
                      </button>
                    </form>
                  </article>
                ))
              ) : (
                <EmptyState label={labels.empty} />
              )}
            </div>
          </section>

          <section className="panel">
            <PanelHeader icon={Building2} title={labels.supplier} action={`${suppliers.length}`} />
            <div className="inventory-settings-list">
              {suppliers.length > 0 ? (
                suppliers.map((supplier) => (
                  <article className="inventory-settings-card" key={supplier.id}>
                    <div>
                      <strong>{supplierOptionLabel(supplier).replace(" - ", " · ")}</strong>
                      <small>{supplier.phone ?? labels.none} · {supplier.email ?? labels.none}</small>
                    </div>
                    <form action={deactivateInventorySupplierAction}>
                      <input name="supplierId" type="hidden" value={supplier.id} />
                      <button className="inventory-edit-button" type="submit" disabled={!canMutate}>
                        {labels.disable}
                      </button>
                    </form>
                  </article>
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
