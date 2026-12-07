"use server";

import { revalidatePath } from "next/cache";
import { getSession } from "@/lib/auth";
import { ChatwootError } from "@/integrations/chatwoot/client";
import { applicationErrorCode } from "@/lib/application/errors";
import type { SocialChannel } from "@/features/integrations/chatwoot-inbox";
import type { AppSession } from "@/lib/session";
import {
  bookSocialAppointment, createSocialAppointmentPatient, findSocialAppointmentPatients,
  loadSocialInbox, replyInSocialInbox, socialAppointmentOptions, socialInboxPage, socialInboxThread,
} from "@/lib/application/integrations/chatwoot-inbox";

async function run<T>(operation: (session: AppSession) => Promise<T>) {
  try {
    const session = await getSession();
    if (!session) return { ok: false as const, error: "chatwoot-forbidden" };
    return { ok: true as const, data: await operation(session) };
  } catch (error) {
    return { ok: false as const, error: error instanceof ChatwootError ? error.code : applicationErrorCode(error, "chatwoot-operation-unconfirmed") };
  }
}

export async function getSocialInboxAction() {
  return run(async session => (await loadSocialInbox(session))?.scope ?? null);
}

export async function getSocialConversationsAction(channel: SocialChannel, page: number) {
  return run(session => socialInboxPage(session, channel, page));
}

export async function getSocialThreadAction(channel: SocialChannel, conversationId: string, before?: string) {
  return run(session => socialInboxThread(session, channel, conversationId, before));
}

export async function sendSocialReplyAction(channel: SocialChannel, conversationId: string, text: string, operationId: string) {
  return run(session => replyInSocialInbox(session, channel, conversationId, text, operationId));
}

export async function getSocialAppointmentOptionsAction(channel: SocialChannel, conversationId: string) {
  return run(session => socialAppointmentOptions(session, channel, conversationId));
}

export async function findSocialAppointmentPatientsAction(channel: SocialChannel, conversationId: string, search: string) {
  return run(session => findSocialAppointmentPatients(session, channel, conversationId, search));
}

export async function createSocialAppointmentPatientAction(channel: SocialChannel, conversationId: string, name: string, phone: string) {
  return run(async session => {
    const patient = await createSocialAppointmentPatient(session, channel, conversationId, name, phone);
    revalidatePath("/patients");
    return patient;
  });
}

export async function bookSocialAppointmentAction(channel: SocialChannel, conversationId: string, fields: FormData) {
  return run(async session => {
    const field = (key: string) => { const value = fields.get(key); return typeof value === "string" ? value.trim() : ""; };
    const appointment = await bookSocialAppointment(session, channel, conversationId, {
      patientId: field("patientId"), providerId: field("providerId"), reason: field("reason"),
      date: field("date"), time: field("time"), duration: Number(field("duration")),
    });
    revalidatePath("/schedule");
    return appointment;
  });
}
