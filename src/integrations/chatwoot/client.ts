import "server-only";
import { optionalProviderFetch } from "@/integrations/optional-http";
import type { SocialChannel, SocialConversation, SocialMessage } from "@/features/integrations/chatwoot-inbox";

/** Required encrypted settings: baseUrl (root HTTPS/trusted internal HTTP origin), apiToken (user API
 * token), accountId and inboxId (positive decimal IDs). The shared HTTP boundary
 * enforces the environment-specific exact-origin allowlist. Chatwoot >=4.19 supports
 * Bearer auth. Patient linking uses a Channel::Api inbox with greetings disabled.
 * The CRM separately verifies explicitly configured Messenger and website inboxes.
 * Official contracts reviewed 2026-11-06:
 * https://developers.chatwoot.com/api-reference/account/get-account-details
 * https://developers.chatwoot.com/api-reference/inboxes/get-an-inbox
 * https://developers.chatwoot.com/api-reference/contacts/create-contact
 * https://developers.chatwoot.com/api-reference/contacts/contact-filter
 * https://developers.chatwoot.com/api-reference/contacts/contact-conversations
 * https://developers.chatwoot.com/api-reference/conversations/create-new-conversation
 *
 * Zero-license-fee self-host target (reviewed 2026-11-06):
 * chatwoot/chatwoot:v4.19.1-ce, or build that release's community source.
 * Core is MIT Expat; enterprise/ is separately licensed and is not required.
 * https://github.com/chatwoot/chatwoot/blob/v4.19.1/LICENSE
 * Core Account#api_and_webhooks_enabled? returns true; account/inbox/contact/
 * conversation controllers live outside enterprise/ and require no paid SSO or
 * management API. Codexdentist keeps its own native audit logs.
 * https://github.com/chatwoot/chatwoot/blob/v4.19.1/app/models/account.rb
 * https://hub.docker.com/r/chatwoot/chatwoot/tags
 * Sidecar: Rails + Sidekiq, dedicated Postgres/pgvector store, local Redis-compatible
 * queue, persistent /app/storage, existing HTTPS proxy; bootstrap with
 * `bundle exec rails db:chatwoot_prepare`. Use a local admin/user API token and
 * dedicated API inbox with greetings/bots/automations disabled. No cloud account,
 * SMTP, paid messaging channel or Chatwoot Enterprise license is needed here.
 */
export class ChatwootError extends Error {
  constructor(public code: string, public status = 503) { super(code); }
}
export function chatwootSettings(secrets: Record<string, string>) {
  let url: URL;
  try { url = new URL(secrets.baseUrl); } catch { throw new ChatwootError("chatwoot-settings-invalid", 409); }
  if (!["https:", "http:"].includes(url.protocol) || url.pathname !== "/" || url.username || url.password || url.search || url.hash ||
      !/^[1-9][0-9]{0,14}$/.test(secrets.accountId ?? "") || !/^[1-9][0-9]{0,14}$/.test(secrets.inboxId ?? "") ||
      !secrets.apiToken || /[\r\n]/.test(secrets.apiToken)) throw new ChatwootError("chatwoot-settings-invalid", 409);
  let publicUrl: URL;
  try { publicUrl = new URL(secrets.publicBaseUrl || url.origin); } catch { throw new ChatwootError("chatwoot-settings-invalid", 409); }
  if ((secrets.publicBaseUrl && publicUrl.protocol !== "https:") || publicUrl.username || publicUrl.password ||
      publicUrl.pathname !== "/" || publicUrl.search || publicUrl.hash) throw new ChatwootError("chatwoot-settings-invalid", 409);
  return { origin: url.origin, publicOrigin: publicUrl.origin, accountId: secrets.accountId, inboxId: secrets.inboxId };
}
type Obj = Record<string, unknown>;
function obj(value: unknown): Obj { return value && typeof value === "object" && !Array.isArray(value) ? value as Obj : {}; }
function id(value: unknown): string {
  const result = typeof value === "number" && Number.isSafeInteger(value) ? String(value) : typeof value === "string" ? value : "";
  if (!/^[1-9][0-9]{0,14}$/.test(result)) throw new ChatwootError("chatwoot-response-invalid");
  return result;
}
async function request(secrets: Record<string, string>, path: string, body?: Obj) {
  const settings = chatwootSettings(secrets);
  try {
    const response = await optionalProviderFetch(`${settings.origin}/api/v1/accounts/${settings.accountId}${path}`, {
      method: body ? "POST" : "GET", cache: "no-store",
      headers: { Authorization: `Bearer ${secrets.apiToken}`, "Content-Type": "application/json" },
      ...(body ? { body: JSON.stringify(body) } : {}),
    });
    if (!response.ok) throw new ChatwootError("chatwoot-provider-unavailable");
    return obj(await response.json());
  } catch (error) {
    if (error instanceof ChatwootError) throw error;
    throw new ChatwootError("chatwoot-provider-unavailable");
  }
}
export async function verifyChatwootConnection(secrets: Record<string, string>): Promise<{ identity: string }> {
  const settings = chatwootSettings(secrets);
  const account = await request(secrets, "");
  if (id(account.id) !== settings.accountId) throw new ChatwootError("chatwoot-account-mismatch", 409);
  await assertChatwootInbox(secrets);
  const social = chatwootSocialSettings(secrets);
  if (social) {
    await Promise.all(Object.entries(social.inboxes).map(async ([channel, inboxId]) => {
      const inbox = await request(secrets, `/inboxes/${inboxId}`);
      if (id(inbox.id) !== inboxId || inbox.channel_type !== socialChannelTypes[channel as SocialChannel])
        throw new ChatwootError("chatwoot-inbox-unsafe", 409);
    }));
  }
  return { identity: `${settings.origin}/accounts/${settings.accountId}` };
}
export async function assertChatwootInbox(secrets: Record<string, string>) {
  const settings = chatwootSettings(secrets);
  const inbox = await request(secrets, `/inboxes/${settings.inboxId}`);
  if (id(inbox.id) !== settings.inboxId || inbox.channel_type !== "Channel::Api" || inbox.greeting_enabled !== false)
    throw new ChatwootError("chatwoot-inbox-unsafe", 409);
}

const socialChannelTypes: Record<SocialChannel, string> = {
  messenger: "Channel::FacebookPage",
  website: "Channel::WebWidget",
};

export function chatwootSocialSettings(secrets: Record<string, string>) {
  const { socialClinicId, messengerInboxId, websiteInboxId } = secrets;
  if (!messengerInboxId && !websiteInboxId) return null;
  if (!/^[\w-]{1,128}$/.test(socialClinicId ?? ""))
    throw new ChatwootError("chatwoot-settings-invalid", 409);
  const inboxes: Partial<Record<SocialChannel, string>> = {};
  if (messengerInboxId) inboxes.messenger = id(messengerInboxId);
  if (websiteInboxId) inboxes.website = id(websiteInboxId);
  if (messengerInboxId && messengerInboxId === websiteInboxId)
    throw new ChatwootError("chatwoot-inbox-unsafe", 409);
  return { clinicId: socialClinicId, inboxes };
}

function readSocialConversation(secrets: Record<string, string>, channel: SocialChannel, row: Obj): SocialConversation {
  const inbox = chatwootSocialSettings(secrets)?.inboxes[channel];
  if (!inbox || String(row.inbox_id) !== inbox || String(row.account_id) !== chatwootSettings(secrets).accountId ||
      obj(row.meta).channel !== socialChannelTypes[channel]) throw new ChatwootError("chatwoot-conversation-mismatch", 404);
  const name = obj(obj(row.meta).sender).name;
  return {
    id: id(row.id), name: typeof name === "string" ? name.slice(0, 200) : "",
    status: typeof row.status === "string" ? row.status : "", canReply: row.can_reply === true,
    unread: typeof row.unread_count === "number" ? row.unread_count : 0,
    activityAt: typeof row.last_activity_at === "number" ? row.last_activity_at : 0,
  };
}

export async function listSocialConversations(secrets: Record<string, string>, channel: SocialChannel, page: number) {
  const inbox = chatwootSocialSettings(secrets)?.inboxes[channel];
  if (!inbox) throw new ChatwootError("chatwoot-inbox-not-configured", 409);
  const params = new URLSearchParams({ inbox_id: inbox, status: "all", assignee_type: "all", page: String(page) });
  const data = obj((await request(secrets, `/conversations?${params}`)).data);
  if (!Array.isArray(data.payload)) throw new ChatwootError("chatwoot-response-invalid");
  const conversations = data.payload.map(row => readSocialConversation(secrets, channel, obj(row)));
  return { conversations, hasMore: conversations.length > 0 };
}

export async function getSocialConversation(secrets: Record<string, string>, channel: SocialChannel, conversationId: string) {
  const row = await request(secrets, `/conversations/${id(conversationId)}`);
  const conversation = readSocialConversation(secrets, channel, row);
  if (conversation.id !== conversationId) throw new ChatwootError("chatwoot-conversation-mismatch", 404);
  return conversation;
}

function readSocialMessage(secrets: Record<string, string>, channel: SocialChannel, conversationId: string, value: unknown): SocialMessage | null {
  const row = obj(value);
  if (String(row.conversation_id) !== conversationId || String(row.inbox_id) !== chatwootSocialSettings(secrets)?.inboxes[channel])
    throw new ChatwootError("chatwoot-conversation-mismatch", 404);
  if (row.private !== false || (row.message_type !== 0 && row.message_type !== 1)) return null;
  return {
    id: id(row.id), content: typeof row.content === "string" ? row.content.slice(0, 12000) : "",
    direction: row.message_type === 0 ? "incoming" : "outgoing", status: messageStatus(row.status),
    createdAt: typeof row.created_at === "number" ? row.created_at : 0,
    hasAttachment: Array.isArray(row.attachments) && row.attachments.length > 0,
  };
}

function messageStatus(value: unknown): SocialMessage["status"] {
  switch (value) {
    case "failed": case "sent": case "delivered": case "read": return value;
    default: return "unknown";
  }
}

export async function listSocialMessages(secrets: Record<string, string>, channel: SocialChannel, conversationId: string, before?: string) {
  const data = await request(secrets, `/conversations/${id(conversationId)}/messages${before ? `?before=${id(before)}` : ""}`);
  if (!Array.isArray(data.payload)) throw new ChatwootError("chatwoot-response-invalid");
  const payload: unknown[] = data.payload;
  return {
    messages: payload.map(row => readSocialMessage(secrets, channel, conversationId, row)).filter(row => row !== null),
    before: payload.length ? id(obj(payload[0]).id) : null,
  };
}

export async function sendSocialMessage(secrets: Record<string, string>, channel: SocialChannel, conversationId: string, content: string, operationId: string) {
  const data = await request(secrets, `/conversations/${id(conversationId)}/messages`, {
    content, message_type: "outgoing", private: false, echo_id: operationId,
  });
  const message = readSocialMessage(secrets, channel, conversationId, data);
  if (!message || message.direction !== "outgoing" || data.echo_id !== operationId)
    throw new ChatwootError("chatwoot-operation-unconfirmed");
  return message;
}
export type ChatwootContact = { id: string; sourceId: string };
function contact(secrets: Record<string, string>, raw: unknown, identifier: string): ChatwootContact {
  const data = obj(raw), settings = chatwootSettings(secrets);
  if (data.identifier !== identifier || !Array.isArray(data.contact_inboxes)) throw new ChatwootError("chatwoot-contact-mismatch", 409);
  const inboxes = data.contact_inboxes.map(obj).filter(row => String(obj(row.inbox).id) === settings.inboxId);
  if (inboxes.length !== 1 || typeof inboxes[0].source_id !== "string" || !/^[A-Za-z0-9_-]{1,160}$/.test(inboxes[0].source_id))
    throw new ChatwootError("chatwoot-contact-mismatch", 409);
  return { id: id(data.id), sourceId: inboxes[0].source_id };
}
export async function readChatwootContact(secrets: Record<string, string>, contactId: string, identifier: string) {
  const data = await request(secrets, `/contacts/${id(contactId)}`);
  return contact(secrets, data.payload ?? data, identifier);
}
export async function findChatwootContact(secrets: Record<string, string>, identifier: string) {
  const data = await request(secrets, "/contacts/filter", { payload: [
    { attribute_key: "identifier", filter_operator: "equal_to", values: [identifier], query_operator: null },
  ] });
  if (!Array.isArray(data.payload)) throw new ChatwootError("chatwoot-response-invalid");
  const exact = data.payload.filter(value => obj(value).identifier === identifier);
  if (exact.length > 1 || Number(obj(data.meta).count ?? exact.length) > exact.length) throw new ChatwootError("chatwoot-contact-ambiguous", 409);
  return exact.length ? contact(secrets, exact[0], identifier) : null;
}
export async function createChatwootContact(secrets: Record<string, string>, identifier: string) {
  const data = await request(secrets, "/contacts", { inbox_id: Number(chatwootSettings(secrets).inboxId), identifier });
  // Current application endpoint wraps the created contact in payload.contact.
  const payload = obj(data.payload);
  return contact(secrets, payload.contact ?? data.payload ?? data, identifier);
}
export type ChatwootConversationRecord = { id: string; status: string; operation: string | null };
export async function listChatwootConversations(secrets: Record<string, string>, linked: ChatwootContact): Promise<ChatwootConversationRecord[]> {
  const data = await request(secrets, `/contacts/${id(linked.id)}/conversations`);
  if (!Array.isArray(data.payload)) throw new ChatwootError("chatwoot-response-invalid");
  const settings = chatwootSettings(secrets);
  return data.payload.map(obj).filter(row => String(row.inbox_id) === settings.inboxId).map(row => {
    if ((row.account_id !== undefined && String(row.account_id) !== settings.accountId) ||
        (obj(obj(row.meta).sender).id !== undefined && String(obj(obj(row.meta).sender).id) !== linked.id))
      throw new ChatwootError("chatwoot-conversation-mismatch", 409);
    return { id: id(row.id), status: ["open", "pending", "resolved", "snoozed"].includes(String(row.status)) ? String(row.status) : "unknown",
      operation: typeof obj(row.additional_attributes).codexdentist_operation === "string" ? obj(row.additional_attributes).codexdentist_operation as string : null };
  });
}
export async function createChatwootConversation(secrets: Record<string, string>, linked: ChatwootContact, operation: string) {
  const settings = chatwootSettings(secrets);
  const data = await request(secrets, "/conversations", { inbox_id: Number(settings.inboxId), contact_id: Number(id(linked.id)),
    source_id: linked.sourceId, status: "open", additional_attributes: { codexdentist_operation: operation } });
  if (String(data.account_id) !== settings.accountId || String(data.inbox_id) !== settings.inboxId)
    throw new ChatwootError("chatwoot-conversation-mismatch", 409);
  return id(data.id);
}
