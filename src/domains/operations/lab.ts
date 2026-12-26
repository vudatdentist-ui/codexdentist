const labStatuses = ["DRAFT", "SENT", "IN_PROGRESS", "READY", "DELIVERED", "CANCELLED"] as const;
export type LabStatus = (typeof labStatuses)[number];

const transitions: Record<LabStatus, LabStatus[]> = {
  DRAFT: ["SENT", "CANCELLED"],
  SENT: ["IN_PROGRESS", "CANCELLED"],
  IN_PROGRESS: ["READY", "CANCELLED"],
  READY: ["DELIVERED", "CANCELLED"],
  DELIVERED: [],
  CANCELLED: [],
};

export function labNextStatuses(status: string): readonly LabStatus[] {
  return labStatuses.includes(status as LabStatus) ? transitions[status as LabStatus] : [];
}
