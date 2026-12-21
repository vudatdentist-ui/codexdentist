"use server";
import { reportApplicationError } from "@/lib/error-reporting";

import type { Prisma } from "@prisma/client";
import { revalidatePath } from "next/cache";
import { redirect } from "next/navigation";
import { requireViewSession } from "@/lib/auth";
import { databaseActorId, requiredString } from "@/lib/form-validation";
import { prisma } from "@/lib/prisma";
import type { AppSession } from "@/lib/session";
import { runSerializableTransaction } from "@/lib/transaction";

export async function confirmPortalAppointmentAction(formData: FormData) {
  const session = await requireViewSession("patient-app");
  const appointmentId = requiredString(formData.get("appointmentId"));

  if (!appointmentId) {
    redirect("/patient-app?notice=portal-appointment-not-found");
  }

  let notice: string | null = null;

  try {
    await runSerializableTransaction(async (tx) => {
      const result = await tx.appointment.updateMany({
        where: {
          id: appointmentId,
          status: "REQUESTED",
          ...portalPatientScope(session),
        },
        data: {
          status: "CONFIRMED",
        },
      });

      if (result.count !== 1) {
        throw new PortalActionError("portal-appointment-not-found");
      }

      await writePortalAuditLog(tx, {
        organizationId: session.organizationId,
        actorId: databaseActorId(session.userId),
        action: "patient_portal.appointment_confirmed",
        entityType: "Appointment",
        entityId: appointmentId,
      });
    });
  } catch (error) {
    reportApplicationError("app/(app)/patient-app/actions", error);
    notice =
      error instanceof PortalActionError ? error.notice : "portal-database";
  }

  if (notice) {
    redirect(`/patient-app?notice=${notice}`);
  }

  revalidatePath("/patient-app");
  redirect("/patient-app?notice=portal-appointment-confirmed");
}

export async function payPortalInvoiceAction(formData: FormData) {
  const session = await requireViewSession("patient-app");
  // Patient portal payment is intentionally request-only. A staff member must
  // confirm and reconcile the receipt in Billing before money is recorded.
  void formData;
  void session;
  redirect("/patient-app?notice=portal-invoice-staff-confirmation-required");

}

export async function acceptPortalTreatmentAction(formData: FormData) {
  const session = await requireViewSession("patient-app");
  const planId = requiredString(formData.get("planId"));

  if (!planId) {
    redirect("/patient-app?notice=portal-plan-not-found");
  }

  let notice: string | null = null;

  try {
    await runSerializableTransaction(async (tx) => {
      const result = await tx.treatmentPlan.updateMany({
        where: {
          id: planId,
          status: "PRESENTED",
          patient: portalPatientScope(session).patient,
        },
        data: {
          status: "ACCEPTED",
        },
      });

      if (result.count !== 1) {
        throw new PortalActionError("portal-plan-not-found");
      }

      await writePortalAuditLog(tx, {
        organizationId: session.organizationId,
        actorId: databaseActorId(session.userId),
        action: "patient_portal.treatment_accepted",
        entityType: "TreatmentPlan",
        entityId: planId,
      });
    });
  } catch (error) {
    reportApplicationError("app/(app)/patient-app/actions", error);
    notice =
      error instanceof PortalActionError ? error.notice : "portal-database";
  }

  if (notice) {
    redirect(`/patient-app?notice=${notice}`);
  }

  revalidatePath("/patient-app");
  redirect("/patient-app?notice=portal-plan-accepted");
}

export async function renewPortalConsentAction(formData: FormData) {
  const session = await requireViewSession("patient-app");
  const patientId = requiredString(formData.get("patientId"));

  if (!patientId) {
    redirect("/patient-app?notice=portal-patient-not-found");
  }

  let notice: string | null = null;

  try {
    const patient = await prisma.patient.findFirst({
      where: {
        id: patientId,
        ...portalPatientScope(session).patient,
      },
      select: {
        id: true,
      },
    });

    if (!patient) {
      notice = "portal-patient-not-found";
    } else {
      const consent = await prisma.patientConsent.create({
        data: {
          patientId,
          status: "GRANTED",
          purpose: "Health data processing for dental care",
          channel: "patient_portal",
          signedAt: new Date(),
          expiresAt: new Date(Date.now() + 365 * 24 * 60 * 60 * 1000),
          version: "vn-simple-v1",
        },
        select: {
          id: true,
        },
      });

      await writePortalAuditLog(prisma, {
        organizationId: session.organizationId,
        actorId: databaseActorId(session.userId),
        action: "patient_portal.consent_renewed",
        entityType: "PatientConsent",
        entityId: consent.id,
        metadata: {
          patientId,
        },
      });
    }
  } catch (error) {
    reportApplicationError("app/(app)/patient-app/actions", error);
    notice = "portal-database";
  }

  if (notice) {
    redirect(`/patient-app?notice=${notice}`);
  }

  revalidatePath("/patient-app");
  redirect("/patient-app?notice=portal-consent-renewed");
}

function portalPatientScope(session: AppSession) {
  const clinicIds = session.activeClinicId
    ? [session.activeClinicId]
    : session.clinicIds;

  return {
    patient: {
      organizationId: session.organizationId,
      clinicId: {
        in: clinicIds,
      },
      ...(session.role === "PATIENT"
        ? {
            portalUserId: session.userId,
          }
        : {}),
    },
  };
}

type PatientPortalDbClient = Prisma.TransactionClient | typeof prisma;

async function writePortalAuditLog(
  client: PatientPortalDbClient,
  input: {
    organizationId: string;
    actorId: string | null;
    action: string;
    entityType: string;
    entityId: string;
    metadata?: Record<string, unknown>;
  },
) {
  await client.auditLog.create({
    data: {
      organizationId: input.organizationId,
      actorId: input.actorId,
      action: input.action,
      entityType: input.entityType,
      entityId: input.entityId,
      metadata: input.metadata as Prisma.InputJsonValue | undefined,
    },
  });
}

class PortalActionError extends Error {
  constructor(readonly notice: string) {
    super(notice);
  }
}
