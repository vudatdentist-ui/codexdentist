import { canUseAllClinics } from "@/lib/permissions";
import type { AppSession } from "@/lib/session";

export function accessibleClinicIds(session: AppSession) {
  if (canUseAllClinics(session)) {
    return session.clinicIds;
  }

  return session.activeClinicId ? [session.activeClinicId] : session.clinicIds;
}
