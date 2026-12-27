import { useEffect, useRef, useState } from "react";
import { X } from "lucide-react";
import { useRouter } from "../navigation/router";
import { IconButton } from "./Button";

const visibleMs = 7000;

/**
 * What a screen has to say: a standing message in place, and the result of the last action
 * floating where it can be read from any scroll position or open dialog.
 *
 * The address names a result only until the screen has taken it, except for a refusal,
 * which stays in the address and on screen until it is dismissed.
 */
export function WorkspaceNotice({ message, notice }: { message?: string | null; notice: string | null }) {
  const router = useRouter();
  const toast = useRef<HTMLDivElement>(null);
  const [shown, setShown] = useState(notice);
  if (notice && notice !== shown) setShown(notice);
  useEffect(() => {
    if (notice || !shown) return;
    const timeout = window.setTimeout(() => setShown(null), visibleMs);
    return () => window.clearTimeout(timeout);
  }, [notice, shown]);
  useEffect(() => {
    const node = toast.current;
    // The top layer keeps it above a dialog that stays open after a refusal.
    if (shown && node?.showPopover && !node.matches(":popover-open")) node.showPopover();
  }, [shown]);
  const dismiss = () => {
    setShown(null);
    const url = new URL(window.location.href);
    if (!url.searchParams.has("notice")) return;
    url.searchParams.delete("notice");
    router.replace(`${url.pathname}${url.search}${url.hash}`, { scroll: false });
  };
  const text = notice ?? shown;
  return (
    <>
      {message ? <div className="schedule-alert">{message}</div> : null}
      {text ? (
        <div className={`schedule-alert action workspace-toast${notice ? " refused" : ""}`} popover="manual" ref={toast} role="status">
          <span>{text}</span>
          <IconButton label="Đóng thông báo" onClick={dismiss} small><X size={16} aria-hidden="true" /></IconButton>
        </div>
      ) : null}
    </>
  );
}
