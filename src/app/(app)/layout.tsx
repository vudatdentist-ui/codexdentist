import type { ReactNode } from "react";
import { WorkspaceStatusBanner } from "@/components/WorkspaceStatusBanner";
import { requireSession } from "@/lib/auth";

export default async function ProtectedLayout({
  children,
}: {
  children: ReactNode;
}) {
  const session = await requireSession();

  return (
    <>
      <WorkspaceStatusBanner session={session} />
      {children}
    </>
  );
}
