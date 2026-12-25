import { AccessDenied } from "@/components/AccessDenied";
import { getSession } from "@/lib/auth";
import { permittedHomeView } from "@/lib/permissions";

export default async function UnauthorizedPage() {
  const session = await getSession();
  return <AccessDenied homeView={session ? permittedHomeView(session) : null} />;
}
