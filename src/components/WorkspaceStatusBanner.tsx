import { DemoWorkspaceBanner } from "@/components/DemoWorkspaceBanner";
import { TrialWorkspaceBanner } from "@/components/TrialWorkspaceBanner";
import type { AppSession } from "@/lib/session";

/** How long a trial or demo clinic still has; nothing for a regular clinic. */
export function WorkspaceStatusBanner({ session }: { session: AppSession }) {
  if (!session.workspaceExpiresAt) return null;
  const Banner = session.isDemo ? DemoWorkspaceBanner : TrialWorkspaceBanner;
  return <Banner expiresAt={session.workspaceExpiresAt} />;
}
