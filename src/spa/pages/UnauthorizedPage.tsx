import { useEffect, useState } from "react";
import { AccessDenied } from "@/components/AccessDenied";
import { permittedHomeView } from "@/lib/permissions";
import type { AppSession } from "@/lib/session";
import { fetchRustJson, SpaApiError } from "../api";
import { getCachedSession, setCachedSession } from "../session-cache";
import { navigateTo } from "@/shared/navigation/router";

export function SpaUnauthorizedPage() {
  const [session, setSession] = useState(getCachedSession);
  useEffect(() => {
    if (session) return;
    let cancelled = false;
    fetchRustJson<{ session: AppSession }>("/auth/me").then(result => {
      if (cancelled) return;
      setCachedSession(result.session);
      setSession(result.session);
    }).catch(error => {
      if (!cancelled && error instanceof SpaApiError && error.status === 401) navigateTo("/login", { replace: true });
    });
    return () => { cancelled = true; };
  }, [session]);
  return <AccessDenied homeView={session ? permittedHomeView(session) : null} />;
}
