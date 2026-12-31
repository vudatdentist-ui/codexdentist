import { Bell, ChevronDown, LayoutGrid, LogOut, Menu, Search, UserRound } from "lucide-react";
import Link from "@/shared/navigation/Link";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { PasskeySettings } from "./PasskeySettings";
import { logoutAction } from "@/spa/actions/app";
import { WorkspaceNotifications, useNotificationReadState } from "@/components/WorkspaceNotifications";
import { viewRoutes, type ViewKey } from "@/lib/permissions";
import type { TaskInboxWorkspace } from "@/lib/task-inbox-types";
import { Button, IconButton, useDismissableDetails, WorkspaceDialog } from "@/shared/ui";
import { WorkspaceIcon } from "@/workspaces/WorkspaceIcon";
import { everydayWorkspaceViews, menuViewFor, shortViewLabel, visibleWorkspaceNavigation, viewFromPath, workspaceShortcuts, workspaceChapters, workspaceStories, type StoryLanguage } from "@/workspaces/workspace-story";

export function AppSidebar({ activeView, language, permittedViews }: {
  activeView: ViewKey; language: StoryLanguage;
  permittedViews: Set<ViewKey>;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [showAll, setShowAll] = useState(false);
  const vi = language === "vi";
  const selected = menuViewFor(activeView, permittedViews);
  const everyday = new Set(everydayWorkspaceViews(permittedViews));
  const allGroups = visibleWorkspaceNavigation(permittedViews, language, query);
  const hiddenCount = [...permittedViews].filter(view => menuViewFor(view, permittedViews) === view && view !== selected && !everyday.has(view)).length;
  const label = vi ? "Không gian làm việc" : "Workspace navigation";
  const bar = useRef<HTMLDivElement>(null);
  // The directory hangs over the page: anything outside it, Escape or a choice puts it away.
  useEffect(() => {
    if (!showAll) return;
    const away = (event: PointerEvent) => { if (event.target instanceof Node && !bar.current?.contains(event.target)) setShowAll(false); };
    const escape = (event: KeyboardEvent) => { if (event.key === "Escape") { setShowAll(false); bar.current?.querySelector<HTMLButtonElement>(".workspace-nav-more")?.focus(); } };
    document.addEventListener("pointerdown", away); document.addEventListener("keydown", escape);
    return () => { document.removeEventListener("pointerdown", away); document.removeEventListener("keydown", escape); };
  }, [showAll]);
  useEffect(() => {
    const desktop = window.matchMedia("(min-width: 1101px)");
    const close = () => { if (desktop.matches) setOpen(false); };
    desktop.addEventListener("change", close);
    return () => desktop.removeEventListener("change", close);
  }, []);
  // Searching always covers every permitted destination, including the folded ones.
  const navigation = (complete: boolean) => {
    const groups = complete ? allGroups : visibleWorkspaceNavigation(permittedViews, language, "")
      .map(group => ({ ...group, views: group.views.filter(view => everyday.has(view) || view === selected) }))
      .filter(group => group.views.length > 0);
    return <>
      {complete && <label className="workspace-nav-search"><Search size={17} aria-hidden="true" />
        <input type="search" value={query} onChange={event => setQuery(event.target.value)} placeholder={vi ? "Tìm công việc..." : "Find a workspace..."} aria-label={vi ? "Tìm trong menu" : "Search navigation"} />
      </label>}
      <nav className="story-nav" aria-label={label}>{groups.map(group => <section className="story-nav-chapter" key={group.chapter}>
        <h2>{workspaceChapters[group.chapter].title[language]}</h2>
        {group.views.map(view => <Link key={view} href={viewRoutes[view]} className={`story-nav-link${selected === view ? " is-current" : ""}`} aria-current={selected === view ? "page" : undefined} onClick={() => { setOpen(false); setShowAll(false); setQuery(""); }}>
          <WorkspaceIcon view={view} /><span>{complete ? workspaceStories[view].label[language] : shortViewLabel(view, language)}</span>
        </Link>)}
      </section>)}{groups.length === 0 && <p className="workspace-caption" role="status">{vi ? "Không tìm thấy. Thử một từ khác." : "No matches. Try another word."}</p>}</nav>
    </>;
  };
  const openMenu = () => setOpen(true);
  const openMenuLabel = vi ? "Mở menu công việc" : "Open workspace menu";
  return <aside className="sidebar story-sidebar">
    <a className="workspace-skip" href="#workspace-content">{vi ? "Chuyển tới nội dung" : "Skip to content"}</a>
    <div className="workspace-brand"><img src="/icons/codexmed-icon.svg" width="38" height="38" alt="" aria-hidden="true" /><div><strong>Codexdentist</strong></div></div>
    <button className="workspace-menu-button" type="button" aria-haspopup="dialog" aria-expanded={open} aria-label={openMenuLabel} onClick={openMenu}><Menu size={21} aria-hidden="true" /><span>Menu</span></button>
    <div className="workspace-desktop-navigation" ref={bar}>{navigation(false)}
      {hiddenCount > 0 && <button className="workspace-nav-more" type="button" aria-expanded={showAll} onClick={() => { setQuery(""); setShowAll(!showAll); }}><LayoutGrid size={19} aria-hidden="true" /><span>{vi ? "Tất cả" : "All"}</span></button>}
      {showAll && <div className="workspace-directory">{navigation(true)}</div>}
    </div>
    <nav className="workspace-shortcuts" aria-label={vi ? "Lối tắt" : "Shortcuts"}>
      {workspaceShortcuts(permittedViews, language).map(({ view, label: shortcut }) => <Link key={view} href={viewRoutes[view]} aria-current={selected === view ? "page" : undefined}><WorkspaceIcon view={view} /><span>{shortcut}</span></Link>)}
      <button type="button" aria-haspopup="dialog" aria-expanded={open} aria-label={openMenuLabel} onClick={openMenu}><Menu size={20} aria-hidden="true" /><span>Menu</span></button>
    </nav>
    <WorkspaceDialog open={open} onClose={() => setOpen(false)} title={label} closeLabel={vi ? "Đóng menu" : "Close menu"} className="workspace-menu-dialog">{navigation(true)}</WorkspaceDialog>
  </aside>;
}

type TopbarProps = {
  activeLanguage: StoryLanguage; alertsLabel: string; allChainsLabel: string; assistant?: ReactNode;
  chainOptions: { id: string; name: string }[]; chainScopeId: string; chainScopeLabel: string;
  children?: ReactNode; currentPath: string; eyebrow: string; inboxLabel: string; languageLabel: string;
  notificationWorkspace?: TaskInboxWorkspace | null;
  onChainScopeChange: (value: string) => void; onLanguageChange: (language: StoryLanguage) => void;
  organizationName: string; roleLabel: string; signOutLabel: string; title: string;
  /** Names the page after another entry, for a clinic-wide screen opened inside a record. */
  titleView?: ViewKey; userName: string;
};
export function AppTopbar({ activeLanguage, allChainsLabel, assistant, chainOptions, chainScopeId, chainScopeLabel,
  children, currentPath, languageLabel, notificationWorkspace, onChainScopeChange, onLanguageChange,
  organizationName, roleLabel, signOutLabel, title, titleView, userName }: TopbarProps) {
  const [notificationsOpen, setNotificationsOpen] = useState(false);
  const account = useDismissableDetails();
  const { readIds, markRead } = useNotificationReadState();
  const unreadCount = (notificationWorkspace?.items ?? []).filter(item => !readIds.has(item.id)).length;
  const vi = activeLanguage === "vi";
  const view = titleView ?? viewFromPath(currentPath);
  const story = view ? workspaceStories[view] : undefined;
  const notificationLabel = vi ? "Thông báo và công việc" : "Notifications and tasks";
  useEffect(() => { document.documentElement.lang = activeLanguage; }, [activeLanguage]);
  return <header className="topbar story-topbar">
    <div className="workspace-utility-bar">
      <div className="workspace-page-heading"><h1 id="workspace-content" tabIndex={-1}>{story?.title[activeLanguage] ?? title}</h1></div>
      <div className="workspace-context-controls">{chainOptions.length > 1 && <label className="select-field compact topbar-chain-field"><span>{chainScopeLabel}</span><select aria-label={chainScopeLabel} value={chainScopeId} onChange={event => onChainScopeChange(event.target.value)}><option value="all">{allChainsLabel}</option>{chainOptions.map(chain => <option value={chain.id} key={chain.id}>{chain.name}</option>)}</select></label>}{children}</div>
      <div className="topbar-actions">
        {assistant}
        <IconButton label={notificationLabel} aria-haspopup="dialog" aria-expanded={notificationsOpen} onClick={() => setNotificationsOpen(true)}><Bell size={19} aria-hidden="true" />{unreadCount > 0 && <span className="notification-badge">{unreadCount > 99 ? "99+" : unreadCount}</span>}</IconButton>
        <details className="workspace-account" ref={account}><summary aria-label={vi ? "Tài khoản của tôi" : "My account"}><UserRound size={18} aria-hidden="true" /><span>{userName}</span><ChevronDown size={14} aria-hidden="true" /></summary>
          <div className="workspace-account-menu"><strong>{userName}</strong><span>{roleLabel}</span><span className="workspace-organization">{organizationName}</span><div className="segmented language-switch" role="group" aria-label={languageLabel}>{(["vi", "en"] as const).map(language => <button key={language} type="button" className={activeLanguage === language ? "active" : ""} aria-pressed={activeLanguage === language} onClick={() => onLanguageChange(language)}>{language.toUpperCase()}</button>)}</div><PasskeySettings vi={vi} /><form action={logoutAction}><Button type="submit"><LogOut size={16} aria-hidden="true" />{signOutLabel}</Button></form></div>
        </details>
      </div>
    </div>
    <WorkspaceDialog open={notificationsOpen} onClose={() => setNotificationsOpen(false)} title={notificationLabel} closeLabel={vi ? "Đóng thông báo" : "Close notifications"} className="workspace-notifications-dialog"><WorkspaceNotifications readIds={readIds} markRead={markRead} currentPath={currentPath} language={activeLanguage} workspace={notificationWorkspace} onClose={() => setNotificationsOpen(false)} /></WorkspaceDialog>
  </header>;
}
