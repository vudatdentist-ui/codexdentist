import type { AppRole } from "@/lib/permissions";

export type StaffDirectoryMember = {
  id: string;
  fullName: string;
  active: boolean;
  roleAssignments: Array<{ role: AppRole; clinicId: string | null; active: boolean }>;
};
