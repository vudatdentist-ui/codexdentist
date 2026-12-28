export type Clinic = {
  id: string;
  chainId?: string | null;
  chainName?: string | null;
  name: string;
  city: string;
  chairs: number;
  doctors: number;
  todayVisits: number;
  utilization: number;
  production: number;
  collection: number;
  pendingClaims: number;
  active?: boolean;
};

export type Appointment = {
  id: string;
  time: string;
  patient: string;
  patientId: string;
  clinicId: string;
  provider: string;
  room: string;
  procedure: string;
  status:
    | "Requested"
    | "Confirmed"
    | "Arrived"
    | "In chair"
    | "Completed"
    | "Needs follow-up"
    | "Cancelled"
    | "No-show";
  duration: number;
  providerId?: string;
  chairId?: string | null;
  startsAt?: string;
  endsAt?: string;
};

export type Patient = {
  id: string;
  patientCode?: string | null;
  /** When the record was last changed; an edit sends it back. */
  updatedAt?: string;
  name: string;
  age: number;
  phone: string;
  email?: string | null;
  gender?: string | null;
  visitReason?: string | null;
  leadSource?: string | null;
  city: string;
  clinicId: string;
  dateOfBirth?: string | null;
  guardianName?: string | null;
  address?: string | null;
  nationalId?: string | null;
  nextVisit: string;
  lastVisit: string;
  balance: number;
  consent: "Granted" | "Needs renewal" | "Partial";
  consentVersion?: string | null;
  consentSignedAt?: string | null;
  reminderEnabled?: boolean;
  consentHistory?: Array<{
    id: string;
    status: "Granted" | "Needs renewal" | "Partial";
    version: string;
    signedAt: string | null;
    recordedAt: string;
    channel: string;
  }>;
  flags: string[];
  treatmentProgress: number;
};

export type TreatmentPlan = {
  id: string;
  patient: string;
  patientId?: string;
  clinicId: string;
  title: string;
  phase: string;
  status:
    | "Draft"
    | "Presented"
    | "Accepted"
    | "In progress"
    | "Completed"
    | "Declined";
  estimatedCost: number;
  patientShare: number;
  tasks: string[];
  createdAt?: string;
};

export type Invoice = {
  id: string;
  patient: string;
  patientId?: string;
  clinicId: string;
  amount: number;
  paidAmount?: number;
  status: "Draft" | "Paid" | "Open" | "Partial" | "Overdue" | "Claim pending" | "Void";
  due: string;
  serviceId?: string;
  serviceCode?: string;
  receiptId?: string;
  creditAllocationId?: string;
  issuedAtMs?: number;
  refundRequestKey?: string;
};

export type CommunityPost = {
  id: string;
  type: "Announcement" | "Case discussion" | "Shift handoff" | "Training" | "Policy";
  author: string;
  clinic: string;
  clinicId?: string | null;
  title: string;
  body: string;
  tags: string[];
  replies: number;
  createdAt?: string;
};

export const communityPosts: CommunityPost[] = [
  {
    id: "c1",
    type: "Shift handoff",
    author: "Linh Tran",
    clinic: "Saigon District 1",
    clinicId: "hcm-q1",
    title: "Implant consult queue needs CBCT review",
    body: "Three implant consults are waiting for CBCT sign-off before treatment plan approval.",
    tags: ["implant", "handoff"],
    replies: 6,
  },
  {
    id: "c2",
    type: "Announcement",
    author: "Ops Team",
    clinic: "All clinics",
    clinicId: null,
    title: "Updated consent wording for health data",
    body: "Front desk should use the updated consent script when onboarding new patients.",
    tags: ["privacy", "front desk"],
    replies: 12,
  },
  {
    id: "c3",
    type: "Training",
    author: "Thao Nguyen",
    clinic: "Ha Noi Tay Ho",
    clinicId: "hn-tayho",
    title: "Pediatric recall workflow",
    body: "Sharing the checklist that reduced missed pediatric recall bookings last week.",
    tags: ["training", "recall"],
    replies: 4,
  },
];

// `|| 0` drops the sign of negative zero, which would otherwise print as "-0 ₫".
export const formatVnd = (amount: number) =>
  (amount || 0).toLocaleString("vi-VN", {
    style: "currency",
    currency: "VND",
    maximumFractionDigits: 0,
  });
