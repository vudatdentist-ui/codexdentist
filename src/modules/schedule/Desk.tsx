import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { OperationalDialog, WorkspaceTabs } from "@/shared/ui";

export type DeskTab = { id: string; label: string; count?: number; content: ReactNode };

const wideEnough = "(min-width: 901px)";
/** Whether the pane has a place beside the work; on a phone what it shows opens over it. */
function useWide() {
  const [wide, setWide] = useState(() => window.matchMedia(wideEnough).matches);
  useEffect(() => {
    const query = window.matchMedia(wideEnough), change = () => setWide(query.matches);
    query.addEventListener("change", change);
    return () => query.removeEventListener("change", change);
  }, []);
  return wide;
}

/**
 * The working screen: a fixed pane beside the work itself. The pane lists what waits for somebody until one item is
 * opened, then shows that item; the work never moves, and only the two parts scroll, never the page.
 */
export function Desk({ children, label, onClose, opened, openedKey, openedLabel, tabs }: {
  children: ReactNode; label: string; onClose: () => void; opened: ReactNode | null; openedKey?: string | null; openedLabel: string; tabs: DeskTab[];
}) {
  const wide = useWide(), pane = useRef<HTMLElement>(null);
  const [chosen, setChosen] = useState(tabs[0]?.id);
  const tab = tabs.find(item => item.id === chosen) ?? tabs[0];
  // Opening an item takes the reader to it; closing gives the place on the board back.
  const last = useRef<string | null>(null);
  useLayoutEffect(() => {
    const place = openedKey ? pane.current?.querySelector<HTMLElement>("h2[tabindex]")
      : last.current ? document.querySelector<HTMLElement>(`.desk-main [data-person="${CSS.escape(last.current)}"]`) : null;
    last.current = openedKey ?? null;
    if (wide) place?.focus({ preventScroll: true });
  }, [openedKey, wide]);
  const keys = (event: KeyboardEvent) => { if (event.key === "Escape" && opened && !(event.target instanceof HTMLSelectElement)) { event.stopPropagation(); onClose(); } };
  return <section className={opened ? "desk has-opened" : "desk"}>
    <div className="desk-main">{children}</div>
    <aside className="desk-pane" aria-label={label} ref={pane} onKeyDown={keys}>
      {opened && wide ? opened : <>
        {tabs.length > 1 && <WorkspaceTabs aria-label={label}>{tabs.map(item => <button key={item.id} type="button" role="tab" id={`desk-tab-${item.id}`} aria-controls="desk-panel" aria-selected={item.id === tab.id} onClick={() => setChosen(item.id)}>{item.label}{item.count ? <span>{item.count}</span> : null}</button>)}</WorkspaceTabs>}
        {tab && <div className="desk-panel" id="desk-panel" {...(tabs.length > 1 ? { role: "tabpanel", "aria-labelledby": `desk-tab-${tab.id}` } : {})}>{tab.content}</div>}
      </>}
    </aside>
    {opened && !wide && <OperationalDialog label={openedLabel} onClose={onClose}>{opened}</OperationalDialog>}
  </section>;
}
