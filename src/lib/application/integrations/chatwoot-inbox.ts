import "server-only";

import { createHash, randomUUID } from "node:crypto";
import { readIntegrationSecrets } from "@/infrastructure/integrations/credential-vault";
import {
  ChatwootError, chatwootSocialSettings, getSocialConversation, listSocialConversations,
  listSocialMessages, sendSocialMessage,
} from "@/integrations/chatwoot/client";
import { socialChannels, type SocialChannel } from "@/features/integrations/chatwoot-inbox";
import { loadOptionalProviderConnection, optionalConnectionIsVerified } from "@/lib/application/integrations/optional-provider-settings";
import { createAppointmentCommand, listAppointmentProviders } from "@/lib/application/scheduling/commands";
import { createPatientCommand } from "@/lib/application/patient/commands";
import { parseDateTimeInVietnam } from "@/lib/form-validation";
import { hasAnyRole } from "@/lib/permissions";
import { prisma } from "@/lib/prisma";
import type { AppSession } from "@/lib/session";
import { accessibleClinicIds } from "@/lib/tenant-scope";

function fail(code: string, status = 400): never { throw new ChatwootError(code, status); }

export async function loadSocialInbox(session: AppSession) {
  if (session.isDemo) return null;
  const organizationId = session.organizationId;
  const connection = await prisma.integrationConnection.findFirst({
    where: { organizationId, provider: "chatwoot", clinicId: null, status: "ACTIVE" },
  });
  if (!connection || !optionalConnectionIsVerified(connection)) return null;
  const secrets = await readIntegrationSecrets(prisma, { organizationId, connectionId: connection.id, provider: "chatwoot" });
  const social = secrets && chatwootSocialSettings(secrets);
  if (!social || !accessibleClinicIds(session).includes(social.clinicId)) return null;
  const scoped = { ...session, activeClinicId: social.clinicId };
  if (!hasAnyRole(scoped, ["OWNER", "FRONT_DESK"])) return null;
  const clinic = await prisma.clinic.findFirst({ where: { id: social.clinicId, organizationId, active: true }, select: { name: true } });
  if (!clinic) return null;
  const effective = await loadOptionalProviderConnection(session, "chatwoot", social.clinicId).catch(error => {
    if (error?.status === 409 || error?.status === 403) return null;
    throw error;
  });
  if (!effective) return null;
  const current = chatwootSocialSettings(effective.secrets);
  if (effective.connection.id !== connection.id || !current || current.clinicId !== social.clinicId) return null;
  return { ...effective, session: scoped, scope: {
    clinicId: social.clinicId, clinicName: clinic.name, channels: socialChannels.filter(channel => Boolean(current.inboxes[channel])),
  } };
}

async function scopedInbox(session: AppSession, channel: SocialChannel) {
  if (!socialChannels.includes(channel)) fail("chatwoot-input-invalid");
  const inbox = await loadSocialInbox(session);
  if (!inbox || !inbox.scope.channels.includes(channel)) fail("chatwoot-inbox-not-configured", 403);
  return inbox;
}

async function scopedConversation(session: AppSession, channel: SocialChannel, conversationId: string) {
  if (!/^[1-9][0-9]{0,14}$/.test(conversationId)) fail("chatwoot-input-invalid");
  const inbox = await scopedInbox(session, channel);
  return { ...inbox, conversation: await getSocialConversation(inbox.secrets, channel, conversationId) };
}

export async function socialInboxPage(session: AppSession, channel: SocialChannel, page: number) {
  if (!Number.isInteger(page) || page < 1 || page > 1000) fail("chatwoot-input-invalid");
  const inbox = await scopedInbox(session, channel);
  return listSocialConversations(inbox.secrets, channel, page);
}

export async function socialInboxThread(session: AppSession, channel: SocialChannel, conversationId: string, before?: string) {
  if (before !== undefined && !/^[1-9][0-9]{0,14}$/.test(before)) fail("chatwoot-input-invalid");
  const { secrets, conversation } = await scopedConversation(session, channel, conversationId);
  return { conversation, operationId: randomUUID(), ...await listSocialMessages(secrets, channel, conversationId, before) };
}

export async function replyInSocialInbox(session: AppSession, channel: SocialChannel, conversationId: string, rawText: string, operationId: string) {
  const text = typeof rawText === "string" ? rawText.trim() : "";
  if (!text || text.length > 2000 || typeof operationId !== "string" || !/^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/.test(operationId))
    fail("chatwoot-input-invalid");
  const { connection, scope, secrets, conversation } = await scopedConversation(session, channel, conversationId);
  if (!conversation.canReply) fail("chatwoot-reply-closed", 409);
  const version = (connection.metadata as { configurationVersion?: string }).configurationVersion;
  const organizationId = session.organizationId;
  const referenceId = `chatwoot-reply-${createHash("sha256").update(JSON.stringify([organizationId, operationId])).digest("hex")}`;

  // Reserve before the only outbound POST. A lost acknowledgement must not cause a duplicate reply.
  await prisma.$transaction(async tx => {
    const active = await tx.$queryRaw<Array<{ id: string }>>`
      SELECT "id" FROM "IntegrationConnection"
      WHERE "id"=${connection.id} AND "organizationId"=${organizationId} AND "provider"='chatwoot'
        AND "status"='ACTIVE' AND "metadata"->>'configurationVersion'=${version}
        AND "metadata"->>'verifiedVersion'=${version} AND "clinicId" IS NULL
        AND EXISTS (SELECT 1 FROM "Clinic" WHERE "id"=${scope.clinicId} AND "organizationId"=${organizationId} AND "active")
        AND NOT EXISTS (SELECT 1 FROM "IntegrationConnection"
          WHERE "organizationId"=${organizationId} AND "provider"='chatwoot' AND "clinicId"=${scope.clinicId})
      FOR SHARE`;
    if (!active.length) fail("chatwoot-connection-changed", 409);
    const reservation = await tx.externalReference.createMany({ skipDuplicates: true, data: {
      id: referenceId, organizationId, clinicId: scope.clinicId, connectionId: connection.id,
      provider: "chatwoot", entityType: "CHATWOOT_REPLY", internalId: operationId, externalId: operationId,
    } });
    if (reservation.count !== 1) fail("chatwoot-operation-unconfirmed", 409);
    await tx.auditLog.create({ data: {
      organizationId, actorId: session.userId, action: "chatwoot.reply_requested", entityType: "ChatwootConversation",
      entityId: conversationId, metadata: { clinicId: scope.clinicId, connectionId: connection.id, channel, operationId },
    } });
  });
  return { message: await sendSocialMessage(secrets, channel, conversationId, text, operationId), nextOperationId: randomUUID() };
}

export async function socialAppointmentOptions(session: AppSession, channel: SocialChannel, conversationId: string) {
  const inbox = await scopedConversation(session, channel, conversationId);
  return listAppointmentProviders(inbox.session, inbox.scope.clinicId);
}

export async function findSocialAppointmentPatients(session: AppSession, channel: SocialChannel, conversationId: string, search: string) {
  const query = typeof search === "string" ? search.trim() : "";
  if (query.length < 2 || query.length > 80) fail("chatwoot-input-invalid");
  const { scope } = await scopedConversation(session, channel, conversationId);
  return prisma.patient.findMany({
    where: { organizationId: session.organizationId, clinicId: scope.clinicId,
      OR: [{ fullName: { contains: query, mode: "insensitive" } }, { phone: { contains: query } }] },
    orderBy: [{ fullName: "asc" }, { id: "asc" }], take: 15,
    select: { id: true, fullName: true, phone: true },
  });
}

export async function createSocialAppointmentPatient(session: AppSession, channel: SocialChannel, conversationId: string, fullName: string, phone: string) {
  if (typeof fullName !== "string" || !fullName.trim() || fullName.length > 150 || typeof phone !== "string" ||
      !/^\+?[0-9][0-9 .()-]{6,22}$/.test(phone.trim())) fail("chatwoot-input-invalid");
  const inbox = await scopedConversation(session, channel, conversationId);
  return createPatientCommand(inbox.session, {
    clinicId: inbox.scope.clinicId, fullName: fullName.trim(), phone: phone.trim(), leadSource: channel === "website" ? "WEBSITE" : "SOCIAL",
    email: null, gender: null, visitReason: null, dateOfBirth: null, guardianName: null, address: null, nationalId: null, medicalAlerts: [],
  });
}

export async function bookSocialAppointment(session: AppSession, channel: SocialChannel, conversationId: string, fields: FormData) {
  const field = (key: string) => { const value = fields.get(key); return typeof value === "string" ? value.trim() : ""; };
  const patientId = field("patientId"), providerId = field("providerId"), reason = field("reason");
  const duration = Number(field("duration"));
  const startsAt = parseDateTimeInVietnam(field("date"), field("time"));
  if (!/^[\w-]{1,128}$/.test(patientId) || !/^[\w-]{1,128}$/.test(providerId) || !reason || reason.length > 250 ||
      !Number.isInteger(duration) || duration < 15 || duration > 240 || startsAt === "invalid") fail("chatwoot-input-invalid");
  const inbox = await scopedConversation(session, channel, conversationId);
  return createAppointmentCommand(inbox.session, {
    clinicId: inbox.scope.clinicId, patientId, providerId, reason, startsAt,
    endsAt: new Date(startsAt.getTime() + duration * 60000), chairId: null,
    conversation: { connectionId: inbox.connection.id, id: conversationId, channel },
  });
}
