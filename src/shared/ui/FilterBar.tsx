"use client";

import { useId, useState, type ReactNode } from "react";
import { SlidersHorizontal } from "lucide-react";

/**
 * One filter row for every list. Wide screens show the fields in place; phones fold them
 * behind a counted button. `folded` keeps them behind the button at every width, for rows
 * whose everyday choice is already offered in `leading`.
 */
export function FilterBar({ activeCount = 0, children, folded = false, label, leading, onOpenChange, open: controlledOpen, summary }: {
  activeCount?: number;
  children: ReactNode;
  folded?: boolean;
  label: string;
  leading?: ReactNode;
  onOpenChange?: (open: boolean) => void;
  open?: boolean;
  summary?: ReactNode;
}) {
  const fieldsId = useId();
  const [ownOpen, setOwnOpen] = useState(false);
  const open = controlledOpen ?? ownOpen;
  return (
    <div className={`filter-bar${folded ? " is-folded" : ""}${leading ? " has-leading" : ""}`} data-open={open}>
      {leading}
      <button className="filter-bar-toggle" type="button" aria-controls={fieldsId} aria-expanded={open} onClick={() => {
        setOwnOpen(!open);
        onOpenChange?.(!open);
      }}>
        <SlidersHorizontal size={16} aria-hidden="true" />
        {label}
        {activeCount > 0 ? <b>{activeCount}</b> : null}
      </button>
      <div className="filter-bar-fields" id={fieldsId}>{children}</div>
      {summary ? <p className="filter-bar-summary">{summary}</p> : null}
    </div>
  );
}
