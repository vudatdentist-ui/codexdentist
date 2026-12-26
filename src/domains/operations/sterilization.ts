const sterilizationStatuses = ["PREPARING", "RUNNING", "PASSED", "FAILED", "RELEASED"] as const;
export type SterilizationStatus = (typeof sterilizationStatuses)[number];

const transitions: Record<SterilizationStatus, SterilizationStatus[]> = {
  PREPARING: ["RUNNING"],
  RUNNING: ["PASSED", "FAILED"],
  PASSED: ["RELEASED"],
  FAILED: [],
  RELEASED: [],
};

export function sterilizationNextStatuses(status: string): readonly SterilizationStatus[] {
  return sterilizationStatuses.includes(status as SterilizationStatus) ? transitions[status as SterilizationStatus] : [];
}
