import type { AppSession } from "@/lib/session";

let cachedSession: AppSession | null = null;

export function getCachedSession(): AppSession | null {
  return cachedSession;
}

export function setCachedSession(session: AppSession | null): boolean {
  const changed = Boolean(
    cachedSession &&
      session &&
      (cachedSession.userId !== session.userId ||
        cachedSession.activeClinicId !== session.activeClinicId ||
        cachedSession.organizationId !== session.organizationId),
  );
  cachedSession = session;
  return changed;
}

export function clearCachedSession(): void {
  cachedSession = null;
}
