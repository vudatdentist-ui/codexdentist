export const socialChannels = ["messenger", "website"] as const;
export type SocialChannel = typeof socialChannels[number];

export type SocialConversation = {
  id: string;
  name: string;
  status: string;
  canReply: boolean;
  unread: number;
  activityAt: number;
};

export type SocialMessage = {
  id: string;
  content: string;
  direction: "incoming" | "outgoing";
  status: "failed" | "sent" | "delivered" | "read" | "unknown";
  createdAt: number;
  hasAttachment: boolean;
};

export type SocialInboxScope = { clinicId: string; clinicName: string; channels: SocialChannel[] };

export type SocialBookingFields = {
  patientId: string;
  providerId: string;
  reason: string;
  date: string;
  time: string;
  duration: number;
};

type Result<T> = Promise<{ ok: true; data: T } | { ok: false; error: string }>;
type Person = { id: string; fullName: string };
type ThreadData = { conversation: SocialConversation; operationId: string; messages: SocialMessage[]; before: string | null };

export type SocialInboxActions = {
  getSocialInboxAction(): Result<SocialInboxScope | null>;
  getSocialConversationsAction(channel: SocialChannel, page: number): Result<{ conversations: SocialConversation[]; hasMore: boolean }>;
  getSocialThreadAction(channel: SocialChannel, conversationId: string, before?: string): Result<ThreadData>;
  sendSocialReplyAction(channel: SocialChannel, conversationId: string, text: string, operationId: string): Result<{ message: SocialMessage; nextOperationId: string }>;
  getSocialAppointmentOptionsAction(channel: SocialChannel, conversationId: string): Result<Person[]>;
  findSocialAppointmentPatientsAction(channel: SocialChannel, conversationId: string, search: string): Result<Array<Person & { phone: string | null }>>;
  createSocialAppointmentPatientAction(channel: SocialChannel, conversationId: string, name: string, phone: string): Result<{ id: string }>;
  bookSocialAppointmentAction(channel: SocialChannel, conversationId: string, fields: FormData): Result<{ id: string }>;
};
