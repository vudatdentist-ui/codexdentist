import type { ReactNode } from "react";

/** Say what is missing; pass `action` when the reader can do something about it here. */
export function EmptyState({ action, label }: { action?: ReactNode; label: string }) {
  return <div className="empty-state"><p>{label}</p>{action}</div>;
}
