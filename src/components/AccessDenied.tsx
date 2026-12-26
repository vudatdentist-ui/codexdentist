"use client";

import Link from "next/link";
import { useEffect, useState } from "react";
import { logoutAction } from "@/app/(app)/actions";
import type { Language } from "@/components/AppLanguage";
import { viewRoutes, type ViewKey } from "@/lib/permissions";
import { languageStorageKey } from "@/shared/browser/preferences";
import { readBrowserStorage } from "@/shared/browser/storage";
import { workspaceStories } from "@/workspaces/workspace-story";
import { Button } from "@/shared/ui";

/** `homeView` is a destination this account may open, or null when it has none (or the session is unknown). */
export function AccessDenied({ homeView }: { homeView: ViewKey | null }) {
  const [language, setLanguage] = useState<Language>("vi");
  useEffect(() => { setLanguage(readBrowserStorage("local", languageStorageKey) === "en" ? "en" : "vi"); }, []);
  const vi = language === "vi";
  return (
    <main className="access-denied app-shell">
      <section className="panel">
        <h1>{vi ? "Bạn chưa có quyền mở trang này" : "You don't have access to this page"}</h1>
        <p>{vi
          ? "Nếu cần dùng trang này trong công việc, hãy nhờ quản lý phòng khám cấp quyền."
          : "If you need it for your work, ask your clinic manager to grant access."}</p>
        <div className="access-denied-actions">
          {homeView && <Link className="primary-button link-button" href={viewRoutes[homeView]}>
            {vi ? `Về ${workspaceStories[homeView].label.vi}` : `Go to ${workspaceStories[homeView].label.en}`}
          </Link>}
          <form action={logoutAction}>
            <Button type="submit">{vi ? "Đăng nhập tài khoản khác" : "Use another account"}</Button>
          </form>
        </div>
      </section>
    </main>
  );
}
