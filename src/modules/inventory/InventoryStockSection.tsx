"use client";

import { useState } from "react";
import { ClipboardList, Inbox, type LucideIcon } from "lucide-react";
import type { Language } from "@/components/AppLanguage";
import { formatVnd } from "@/lib/data";
import type { InventoryWorkspace } from "@/lib/inventory-types";
import { normalizeSearchText } from "@/shared/search";
import { Button, DataTable, FilterBar, PanelHeader, type DataColumn } from "@/shared/ui";

type InventoryItem = InventoryWorkspace["items"][number];
export type InventoryStockGroup = { groupItems: InventoryItem[]; groupName: string };

type Labels = Record<"unitCost" | "edit" | "empty" | "group" | "inventoryValue" | "item" | "lowStock" | "min" | "onHand" | "stockByCategory", string>;

const sectionText = {
  vi: { allGroups: "Tất cả nhóm", filters: "Bộ lọc", noMatch: "Không có vật tư phù hợp", onlyLow: "Chỉ hiện vật tư sắp hết", search: "Tìm vật tư, mã, nhóm, nhãn..." },
  en: { allGroups: "All groups", filters: "Filters", noMatch: "No matching items", onlyLow: "Only low stock", search: "Search item, code, group, tag..." },
};

export function InventoryAttentionList({ count, icon, rows, title }: { count: number; icon: LucideIcon; rows: Array<{ detail: string; id: string; name: string }>; title: string }) {
  return (
    <section className="panel inventory-attention">
      <PanelHeader icon={icon} title={title} action={`${count}`} />
      <ul>{rows.map((row) => <li key={row.id}><strong>{row.name}</strong><span>{row.detail}</span></li>)}</ul>
    </section>
  );
}

/** What needs attention first, then every item in one searchable table. */
export function InventoryStockSection({ canMutate, groups, labels, language, lowStock, onEdit }: {
  canMutate: boolean;
  groups: InventoryStockGroup[];
  labels: Labels;
  language: Language;
  lowStock: InventoryItem[];
  onEdit: (itemId: string) => void;
}) {
  const [search, setSearch] = useState("");
  const [group, setGroup] = useState("all");
  const [onlyLow, setOnlyLow] = useState(false);
  const text = sectionText[language];
  const lowIds = new Set(lowStock.map((item) => item.id));
  const query = normalizeSearchText(search);
  const all = groups.flatMap(({ groupItems, groupName }) => groupItems.map((item) => ({ groupName, item })));
  const rows = all.filter(({ groupName, item }) =>
    (group === "all" || groupName === group) &&
    (!onlyLow || lowIds.has(item.id)) &&
    (!query || normalizeSearchText([item.code, item.name, item.category, groupName, ...item.tags.map((tag) => tag.name)].join(" ")).includes(query)));
  const value = rows.reduce((total, { item }) => total + item.onHandQuantity * (item.averageUnitCost ?? 0), 0);
  const columns: Array<DataColumn<(typeof all)[number]>> = [
    { key: "item", header: labels.item, cell: ({ item }) => (
      <span className="cell-stack"><strong>{item.name}</strong><small>{[item.code, ...(item.tags.length > 0 ? item.tags.map((tag) => tag.name) : [item.category])].join(" · ")}</small></span>
    ) },
    { key: "group", header: labels.group, cell: ({ groupName }) => groupName },
    { key: "onHand", header: labels.onHand, align: "end", cell: ({ item }) => <span className={lowIds.has(item.id) ? "cell-warning" : undefined}>{item.onHandQuantity} {item.unit}{lowIds.has(item.id) ? ` · ${labels.lowStock}` : ""}</span> },
    { key: "minimum", header: labels.min, align: "end", cell: ({ item }) => item.minimumStock > 0 ? item.minimumStock : "-" },
    { key: "cost", header: labels.unitCost, align: "end", cell: ({ item }) => formatVnd(item.averageUnitCost ?? 0) },
    { key: "edit", header: "", align: "end", cell: ({ item }) => (
      <Button compact disabled={!canMutate} onClick={() => onEdit(item.id)}>{labels.edit}<span className="visually-hidden"> {item.name}</span></Button>
    ) },
  ];

  return (
    <>
      {lowStock.length > 0 ? (
        <InventoryAttentionList icon={Inbox} title={labels.lowStock} count={lowStock.length} rows={lowStock.slice(0, 8).map((item) => ({ id: item.id, name: item.name, detail: `${item.onHandQuantity}/${item.minimumStock} ${item.unit}` }))} />
      ) : null}
      <section className="panel">
        <PanelHeader icon={ClipboardList} title={labels.stockByCategory} action={rows.length === all.length ? `${all.length}` : `${rows.length}/${all.length}`} />
        <FilterBar
          activeCount={(group === "all" ? 0 : 1) + (onlyLow ? 1 : 0)}
          label={text.filters}
          leading={<input aria-label={text.search} onChange={(event) => setSearch(event.target.value)} placeholder={text.search} type="search" value={search} />}
          summary={`${labels.inventoryValue}: ${formatVnd(value)}`}
        >
          <label>
            <span>{labels.group}</span>
            <select onChange={(event) => setGroup(event.target.value)} value={group}>
              <option value="all">{text.allGroups}</option>
              {groups.map(({ groupItems, groupName }) => <option key={groupName} value={groupName}>{groupName} ({groupItems.length})</option>)}
            </select>
          </label>
          <label className="filter-check"><input checked={onlyLow} onChange={(event) => setOnlyLow(event.target.checked)} type="checkbox" />{text.onlyLow}</label>
        </FilterBar>
        <DataTable caption={labels.stockByCategory} columns={columns} empty={all.length > 0 ? text.noMatch : labels.empty} language={language} pageSize={25} rowKey={({ item }) => item.id} rows={rows} />
      </section>
    </>
  );
}
