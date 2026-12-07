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
