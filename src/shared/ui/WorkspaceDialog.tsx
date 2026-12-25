"use client";
import { useEffect, useId, useRef, type ReactNode, type KeyboardEvent } from "react";
import { X } from "lucide-react";
import { IconButton } from "./Button";

export function WorkspaceDialog({ open, onClose, title, closeLabel, className = "", hideHeader = false, children }: {
  open: boolean; onClose: () => void; title: string; closeLabel: string;
  className?: string; hideHeader?: boolean; children: ReactNode;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  const opener = useRef<HTMLElement | null>(null);
  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    if (open && !dialog.open) {
      opener.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      dialog.showModal();
    }
    if (!open && dialog.open) dialog.close();
    if (!open) return;
    const previous = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    return () => {
      document.body.style.overflow = previous;
      // Conditional operational dialogs are removed rather than natively closed.
      if (opener.current?.isConnected) opener.current.focus({ preventScroll: true });
    };
  }, [open]);
  function containTab(event: KeyboardEvent<HTMLDialogElement>) {
    if (event.key !== "Tab") return;
    const dialog = event.currentTarget;
    const targets = [...dialog.querySelectorAll<HTMLElement>(
      'a[href],button:not([disabled]),input:not([disabled]):not([type="hidden"]),select:not([disabled]),textarea:not([disabled]),summary,[tabindex]:not([tabindex="-1"])',
    )].filter(node => node.tabIndex >= 0 && !node.matches(":disabled") && !node.closest("[inert]") && node.getClientRects().length > 0 && getComputedStyle(node).visibility !== "hidden");
    const first = targets[0];
    const last = targets[targets.length - 1];
    if (!first || !last) { event.preventDefault(); dialog.focus(); return; }
    const active = document.activeElement;
    // Keep keyboard traversal inside the dialog when native focus would leave it.
    if (event.shiftKey && (active === first || active === dialog || !dialog.contains(active))) {
      event.preventDefault(); last.focus();
    } else if (!event.shiftKey && (active === last || active === dialog || !dialog.contains(active))) {
      event.preventDefault(); first.focus();
    }
  }
  return (
    <dialog ref={ref} className={`workspace-dialog ${className}`} aria-labelledby={hideHeader ? undefined : titleId} aria-label={hideHeader ? title : undefined} onKeyDown={containTab}
      onCancel={event => { event.preventDefault(); onClose(); }} onClose={onClose}
      onClick={event => { if (event.target === event.currentTarget) onClose(); }}>
      <div className="workspace-dialog-surface">
        {!hideHeader && <header className="workspace-dialog-heading"><h2 id={titleId}>{title}</h2>
          <IconButton label={closeLabel} onClick={onClose}><X size={20} aria-hidden="true" /></IconButton>
        </header>}
        {open ? children : null}
      </div>
    </dialog>
  );
}

/** A dialog whose content brings its own heading and actions. */
export function OperationalDialog({ label, onClose, children }: {
  label: string; onClose: () => void; children: ReactNode;
}) {
  return <WorkspaceDialog open onClose={onClose} title={label} closeLabel={label}
    hideHeader className="operational-dialog">{children}</WorkspaceDialog>;
}
