"use client";

import { X } from "lucide-react";
import { createInventoryItemAction, createInventoryItemGroupAction, createInventorySupplierAction, createInventoryTagAction, createPurchaseOrderAction, receivePurchaseOrderAction, recordInventoryMovementAction, updateEquipmentAssetAction, updateInventoryItemAction } from "@/app/(app)/inventory/actions";
import { MoneyInput } from "@/components/MoneyInput";
import { formatVnd } from "@/lib/data";
import { Button, IconButton, OperationalDialog } from "@/shared/ui";
import { InventorySupplierPicker, displayStatus, supplierOptionLabel, uiText } from "./inventory-shared";
import type { InventoryModel } from "./inventory-model";

type Props = Pick<InventoryModel, "canMutate" | "clinics" | "editingEquipmentAsset" | "editingInventoryItem" | "inventoryAdvancedLabels" | "inventoryModal" | "inventorySection" | "inventoryTags" | "itemGroups" | "items" | "labels" | "language" | "openPurchaseOrders" | "setInventoryModal" | "suppliers">;

export function InventoryDialogs({ canMutate, clinics, editingEquipmentAsset, editingInventoryItem, inventoryAdvancedLabels, inventoryModal, inventorySection, inventoryTags, itemGroups, items, labels, language, openPurchaseOrders, setInventoryModal, suppliers }: Props) {
  return (
    <>
      {inventoryModal && (
        <OperationalDialog label={labels.heading} onClose={() => setInventoryModal(null)}>
          <div className="progress-modal inventory-modal" onClick={(event) => event.stopPropagation()}>
            <div className="progress-modal-header">
              <div>
                <span>{labels.eyebrow}</span>
                <h3>
                  {inventoryModal === "item"
                    ? labels.addItem
                    : inventoryModal === "supplier"
                      ? labels.addSupplier
                      : inventoryModal === "itemGroup"
                        ? labels.addGroup
                        : inventoryModal === "tag"
                          ? labels.addTag
                      : inventoryModal === "movement"
                        ? labels.movement
                        : inventoryModal === "purchaseOrder"
                          ? labels.createPo
                          : inventoryModal === "editItem"
                            ? labels.editItem
                            : inventoryModal === "editEquipment"
                              ? labels.editEquipment
                              : labels.receive}
                </h3>
              </div>
              <IconButton onClick={() => setInventoryModal(null)} label={labels.close}>
                <X size={16} />
              </IconButton>
            </div>

            {inventoryModal === "item" && (
              <form action={createInventoryItemAction} className="staff-form modal-form-grid">
                <label>
                  {labels.clinic}
                  <select name="clinicId" disabled={!canMutate}>
                    <option value="all">{uiText[language].allClinics}</option>
                    {clinics.map((clinic) => (
                      <option value={clinic.id} key={clinic.id}>{clinic.name}</option>
                    ))}
                  </select>
                </label>
                <label>{labels.name}<input name="name" disabled={!canMutate} required /></label>
                <input name="category" type="hidden" value={labels.defaultCategory} readOnly />
                <label>
                  {labels.group}
                  <select name="groupId" disabled={!canMutate || itemGroups.length === 0}>
                    <option value="">{labels.categoryPlaceholder}</option>
                    {itemGroups.map((group) => (
                      <option value={group.id} key={group.id}>{group.name}</option>
                    ))}
                  </select>
                </label>
                <label>
                  {labels.unit}
                  <input
                    name="unit"
                    disabled={!canMutate}
                    list="inventory-unit-options"
                    placeholder={labels.unitPlaceholder}
                  />
                </label>
                <label>{labels.min}<input name="minimumStock" inputMode="numeric" defaultValue="0" disabled={!canMutate} /></label>
                <label>{labels.onHand}<input name="onHandQuantity" inputMode="numeric" defaultValue="0" disabled={!canMutate} /></label>
                <label>{labels.cost}<MoneyInput name="averageUnitCost" disabled={!canMutate} /></label>
                <InventorySupplierPicker
                  disabled={!canMutate}
                  label={labels.supplier}
                  placeholder={labels.supplierPlaceholder}
                  suppliers={suppliers}
                />
                <div className="inventory-tag-picker clinical-wide">
                  <span>{labels.tags}</span>
                  <div>
                    {inventoryTags.map((tag) => (
                      <label key={tag.id}>
                        <input name="tagIds" type="checkbox" value={tag.id} disabled={!canMutate} />
                        {tag.name}
                      </label>
                    ))}
                  </div>
                </div>
                <label className="inventory-check-card clinical-wide">
                  <input name="lotTracked" type="checkbox" disabled={!canMutate} />
                  <span>
                    <strong>{labels.lotTracked}</strong>
                    <small>{labels.lotTrackedHint}</small>
                  </span>
                </label>
                <div className="progress-modal-actions">
                  <Button onClick={() => setInventoryModal(null)}>{labels.cancel}</Button>
                  <Button variant="primary" type="submit" disabled={!canMutate}>{labels.save}</Button>
                </div>
              </form>
            )}

            {inventoryModal === "editItem" && editingInventoryItem && (
              <form action={updateInventoryItemAction} className="staff-form modal-form-grid">
                <input name="itemId" type="hidden" value={editingInventoryItem.id} />
                <label>
                  {labels.clinic}
                  <select name="clinicId" defaultValue={editingInventoryItem.clinicId ?? "all"} disabled={!canMutate}>
                    <option value="all">{uiText[language].allClinics}</option>
                    {clinics.map((clinic) => (
                      <option value={clinic.id} key={clinic.id}>{clinic.name}</option>
                    ))}
                  </select>
                </label>
                <label>{labels.name}<input name="name" defaultValue={editingInventoryItem.name} disabled={!canMutate} required /></label>
                <input name="category" type="hidden" value={editingInventoryItem.category} readOnly />
                <label>
                  {labels.group}
                  <select name="groupId" defaultValue={editingInventoryItem.groupId ?? ""} disabled={!canMutate || itemGroups.length === 0}>
                    <option value="">{labels.categoryPlaceholder}</option>
                    {itemGroups.map((group) => (
                      <option value={group.id} key={group.id}>{group.name}</option>
                    ))}
                  </select>
                </label>
                <label>
                  {labels.unit}
                  <input
                    name="unit"
                    defaultValue={editingInventoryItem.unit}
                    disabled={!canMutate}
                    list="inventory-unit-options"
                    placeholder={labels.unitPlaceholder}
                  />
                </label>
                <label>{labels.min}<input name="minimumStock" inputMode="numeric" defaultValue={editingInventoryItem.minimumStock} disabled={!canMutate} /></label>
                <label>{labels.cost}<MoneyInput name="averageUnitCost" defaultValue={editingInventoryItem.averageUnitCost ?? ""} disabled={!canMutate} /></label>
                <InventorySupplierPicker
                  defaultSupplierId={editingInventoryItem.supplierId}
                  disabled={!canMutate}
                  label={labels.supplier}
                  placeholder={labels.supplierPlaceholder}
                  suppliers={suppliers}
                />
                <div className="inventory-tag-picker clinical-wide">
                  <span>{labels.tags}</span>
                  <div>
                    {inventoryTags.map((tag) => (
                      <label key={tag.id}>
                        <input
                          name="tagIds"
                          type="checkbox"
                          value={tag.id}
                          defaultChecked={editingInventoryItem.tags.some((itemTag) => itemTag.id === tag.id)}
                          disabled={!canMutate}
                        />
                        {tag.name}
                      </label>
                    ))}
                  </div>
                </div>
                <label className="inventory-check-card clinical-wide">
                  <input name="lotTracked" type="checkbox" defaultChecked={editingInventoryItem.lotTracked} disabled={!canMutate} />
                  <span>
                    <strong>{labels.lotTracked}</strong>
                    <small>{labels.lotTrackedHint}</small>
                  </span>
                </label>
                <div className="progress-modal-actions">
                  <Button onClick={() => setInventoryModal(null)}>{labels.cancel}</Button>
                  <Button variant="primary" type="submit" disabled={!canMutate}>{labels.save}</Button>
                </div>
              </form>
            )}

            {inventoryModal === "supplier" && (
              <form action={createInventorySupplierAction} className="staff-form modal-form-grid" onSubmit={() => setInventoryModal(null)}>
                <input name="returnSection" type="hidden" value={inventorySection === "settings" ? "settings" : "procurement"} />
                <label>{labels.name}<input name="name" disabled={!canMutate} required /></label>
                <label>{labels.phone}<input name="phone" disabled={!canMutate} /></label>
                <label>{labels.email}<input name="email" type="email" disabled={!canMutate} /></label>
                <div className="progress-modal-actions">
                  <Button onClick={() => setInventoryModal(null)}>{labels.cancel}</Button>
                  <Button variant="primary" type="submit" disabled={!canMutate}>{labels.save}</Button>
                </div>
              </form>
            )}

            {inventoryModal === "itemGroup" && (
              <form action={createInventoryItemGroupAction} className="staff-form modal-form-grid" onSubmit={() => setInventoryModal(null)}>
                <label>{labels.name}<input name="name" disabled={!canMutate} required /></label>
                <div className="progress-modal-actions">
                  <Button onClick={() => setInventoryModal(null)}>{labels.cancel}</Button>
                  <Button variant="primary" type="submit" disabled={!canMutate}>{labels.save}</Button>
                </div>
              </form>
            )}

            {inventoryModal === "tag" && (
              <form action={createInventoryTagAction} className="staff-form modal-form-grid" onSubmit={() => setInventoryModal(null)}>
                <label>{labels.name}<input name="name" placeholder={language === "vi" ? "Nội nha" : "Endodontics"} disabled={!canMutate} required /></label>
                <label>{labels.color}<input name="color" type="color" defaultValue="#64748b" disabled={!canMutate} /></label>
                <div className="progress-modal-actions">
                  <Button onClick={() => setInventoryModal(null)}>{labels.cancel}</Button>
                  <Button variant="primary" type="submit" disabled={!canMutate}>{labels.save}</Button>
                </div>
              </form>
            )}

            {inventoryModal === "movement" && (
              <form
                action={recordInventoryMovementAction}
                className="staff-form modal-form-grid"
                onSubmit={(event) => {
                  const type = new FormData(event.currentTarget).get("type");
                  const decreasesStock =
                    type === "CONSUMPTION" || type === "WASTE" || type === "TRANSFER_OUT";

                  if (decreasesStock && !window.confirm(labels.movementConfirm)) {
                    event.preventDefault();
                    return;
                  }

                  setInventoryModal(null);
                }}
              >
                <label>
                  {labels.item}
                  <select name="itemId" disabled={!canMutate || items.length === 0} required>
                    {items.map((item) => (
                      <option value={item.id} key={item.id}>{item.name} ({item.onHandQuantity} {item.unit})</option>
                    ))}
                  </select>
                </label>
                <label>
                  {labels.movementType}
                  <select name="type" disabled={!canMutate}>
                    <option value="PURCHASE">{displayStatus("PURCHASE", language)}</option>
                    <option value="CONSUMPTION">{displayStatus("CONSUMPTION", language)}</option>
                    <option value="WASTE">{displayStatus("WASTE", language)}</option>
                    <option value="TRANSFER_IN">{displayStatus("TRANSFER_IN", language)}</option>
                    <option value="TRANSFER_OUT">{displayStatus("TRANSFER_OUT", language)}</option>
                    <option value="RETURN">{displayStatus("RETURN", language)}</option>
                  </select>
                </label>
                <label>{labels.quantity}<input name="quantity" inputMode="numeric" disabled={!canMutate} required /></label>
                <label>{labels.unitCost}<MoneyInput name="unitCost" disabled={!canMutate} /></label>
                <label className="clinical-wide">{labels.note}<textarea name="note" disabled={!canMutate} /></label>
                <div className="progress-modal-actions">
                  <Button onClick={() => setInventoryModal(null)}>{labels.cancel}</Button>
                  <Button variant="primary" type="submit" disabled={!canMutate || items.length === 0}>{labels.movement}</Button>
                </div>
              </form>
            )}

            {inventoryModal === "purchaseOrder" && (
              <form action={createPurchaseOrderAction} className="staff-form modal-form-grid" onSubmit={() => setInventoryModal(null)}>
                <label>
                  {labels.clinic}
                  <select name="clinicId" disabled={!canMutate}>
                    <option value="all">{uiText[language].allClinics}</option>
                    {clinics.map((clinic) => (
                      <option value={clinic.id} key={clinic.id}>{clinic.name}</option>
                    ))}
                  </select>
                </label>
                <label>
                  {labels.supplier}
                  <select name="supplierId" disabled={!canMutate || suppliers.length === 0} required>
                    {suppliers.map((supplier) => (
                      <option value={supplier.id} key={supplier.id}>{supplierOptionLabel(supplier)}</option>
                    ))}
                  </select>
                </label>
                <label>
                  {labels.item}
                  <select name="itemId" disabled={!canMutate || items.length === 0} required>
                    {items.map((item) => (
                      <option value={item.id} key={item.id}>{item.name}</option>
                    ))}
                  </select>
                </label>
                <label>{labels.quantity}<input name="quantity" inputMode="numeric" disabled={!canMutate} required /></label>
                <label>{labels.unitCost}<MoneyInput name="unitCost" disabled={!canMutate} required /></label>
                <label>{inventoryAdvancedLabels.expectedAt}<input name="expectedAt" type="date" disabled={!canMutate} /></label>
                <div className="progress-modal-actions">
                  <Button onClick={() => setInventoryModal(null)}>{labels.cancel}</Button>
                  <Button variant="primary" type="submit" disabled={!canMutate || suppliers.length === 0 || items.length === 0}>{labels.createPo}</Button>
                </div>
              </form>
            )}

            {inventoryModal === "receive" && (
              <form action={receivePurchaseOrderAction} className="staff-form modal-form-grid" onSubmit={() => setInventoryModal(null)}>
                <label>
                  {inventoryAdvancedLabels.purchaseOrder}
                  <select name="purchaseOrderId" disabled={!canMutate || openPurchaseOrders.length === 0} required>
                    {openPurchaseOrders.map((order) => (
                      <option value={order.id} key={order.id}>{order.poNo} - {order.supplierName} - {formatVnd(order.totalAmount)}</option>
                    ))}
                  </select>
                </label>
                <label>{inventoryAdvancedLabels.lotNo}<input name="lotNo" disabled={!canMutate} /></label>
                <label>{labels.quantity}<input name="receiveQuantity" inputMode="numeric" disabled={!canMutate} /></label>
                <label>{inventoryAdvancedLabels.expiresAt}<input name="expiresAt" type="date" disabled={!canMutate} /></label>
                <div className="progress-modal-actions">
                  <Button onClick={() => setInventoryModal(null)}>{labels.cancel}</Button>
                  <Button variant="primary" type="submit" disabled={!canMutate || openPurchaseOrders.length === 0}>{labels.receive}</Button>
                </div>
              </form>
            )}

            {inventoryModal === "editEquipment" && editingEquipmentAsset && (
              <form action={updateEquipmentAssetAction} className="staff-form modal-form-grid" onSubmit={() => setInventoryModal(null)}>
                <input name="assetId" type="hidden" value={editingEquipmentAsset.id} />
                <label>
                  {labels.clinic}
                  <select name="clinicId" defaultValue={editingEquipmentAsset.clinicId ?? "all"} disabled={!canMutate}>
                    <option value="all">{uiText[language].allClinics}</option>
                    {clinics.map((clinic) => (
                      <option value={clinic.id} key={clinic.id}>{clinic.name}</option>
                    ))}
                  </select>
                </label>
                <label>{labels.name}<input name="name" defaultValue={editingEquipmentAsset.name} disabled={!canMutate} required /></label>
                <label>{labels.category}<input name="category" defaultValue={editingEquipmentAsset.category} disabled={!canMutate} /></label>
                <label>{labels.serialNo}<input name="serialNo" defaultValue={editingEquipmentAsset.serialNo ?? ""} disabled={!canMutate} /></label>
                <label>{labels.cost}<MoneyInput name="cost" defaultValue={editingEquipmentAsset.cost ?? ""} disabled={!canMutate} /></label>
                <label>{labels.purchasedAt}<input name="purchasedAt" type="date" defaultValue={editingEquipmentAsset.purchasedAtIso ?? ""} disabled={!canMutate} /></label>
                <label>{labels.warrantyEndsAt}<input name="warrantyEndsAt" type="date" defaultValue={editingEquipmentAsset.warrantyEndsAtIso ?? ""} disabled={!canMutate} /></label>
                <label>
                  {labels.status}
                  <select name="status" defaultValue={editingEquipmentAsset.status} disabled={!canMutate}>
                    <option value="ACTIVE">{displayStatus("ACTIVE", language)}</option>
                    <option value="MAINTENANCE">{displayStatus("MAINTENANCE", language)}</option>
                    <option value="RETIRED">{displayStatus("RETIRED", language)}</option>
                    <option value="LOST">{displayStatus("LOST", language)}</option>
                  </select>
                </label>
                <div className="progress-modal-actions">
                  <Button onClick={() => setInventoryModal(null)}>{labels.cancel}</Button>
                  <Button variant="primary" type="submit" disabled={!canMutate}>{labels.save}</Button>
                </div>
              </form>
            )}
          </div>
        </OperationalDialog>
      )}
    </>
  );
}
