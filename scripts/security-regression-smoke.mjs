import { createHash, randomBytes } from "node:crypto";
import { PrismaPg } from "@prisma/adapter-pg";
import { PrismaClient } from "@prisma/client";
import { action, login, requireDisposableInstallation, workspace } from "./api-client.mjs";

const ownerEmail = "owner@nhavista.vn";
const prisma = new PrismaClient({
  adapter: new PrismaPg({ connectionString: process.env.DATABASE_URL }),
});

async function main() {
  requireDisposableInstallation();
  const cookie = await login("manager@nhavista.vn");
  const owner = await prisma.user.findUniqueOrThrow({
    where: {
      email: ownerEmail,
    },
    select: {
      id: true,
      organizationId: true,
      active: true,
      role: true,
      clinics: {
        take: 1,
        select: {
          clinicId: true,
        },
      },
      roleAssignments: {
        where: {
          active: true,
        },
        select: {
          role: true,
        },
      },
    },
  });

  const tokenCountBefore = await prisma.passwordResetToken.count({
    where: {
      userId: owner.id,
    },
  });

  const responses = await Promise.all([
    action(cookie, "settings/toggleStaffStatusAction", { userId: owner.id, active: "false" }),
    action(cookie, "settings/updateStaffRoleAction", {
      userId: owner.id,
      assignmentRoles: ["FRONT_DESK"],
    }),
    action(cookie, "settings/createStaffPasswordSetupLinkAction", { userId: owner.id }),
  ]);
  const ownerAfter = await prisma.user.findUniqueOrThrow({
    where: {
      id: owner.id,
    },
    select: {
      active: true,
      role: true,
      roleAssignments: {
        where: {
          active: true,
        },
        select: {
          role: true,
        },
      },
    },
  });
  const tokenCountAfter = await prisma.passwordResetToken.count({
    where: {
      userId: owner.id,
    },
  });

  if (responses.some(({ status }) => status !== 403)) {
    throw new Error(`Owner changes were not all denied: ${responses.map(({ status }) => status)}`);
  }

  if (
    !ownerAfter.active ||
    ownerAfter.role !== "OWNER" ||
    !ownerAfter.roleAssignments.some((assignment) => assignment.role === "OWNER") ||
    tokenCountAfter !== tokenCountBefore
  ) {
    throw new Error("A clinic manager changed owner credentials or authorization.");
  }

  const marker = `credential-leak-${Date.now()}`;
  const notification = await prisma.notification.create({
    data: {
      organizationId: owner.organizationId,
      clinicId: owner.clinics[0]?.clinicId ?? null,
      userId: owner.id,
      channel: "EMAIL",
      status: "FAILED",
      templateKey: "PASSWORD_RESET",
      recipient: ownerEmail,
      subject: "Credential regression",
      body: `https://example.test/reset-password?token=${marker}`,
    },
  });

  try {
    for (const view of ["dashboard", "task-inbox", "settings"]) {
      const result = await workspace(cookie, view);

      if (result.status !== 200 || result.text.includes(marker)) {
        throw new Error(`A credential notification leaked into another user's ${view}.`);
      }
    }
  } finally {
    await prisma.notification.delete({
      where: {
        id: notification.id,
      },
    });
  }

  await assertPasswordResetSingleUse(owner);
  console.log("ok security regression smoke");
}

async function assertPasswordResetSingleUse(owner) {
  const original = await prisma.user.findUniqueOrThrow({
    where: {
      id: owner.id,
    },
    select: {
      mustChangePassword: true,
      passwordChangedAt: true,
      passwordHash: true,
    },
  });
  const token = randomBytes(32).toString("base64url");
  const resetToken = await prisma.passwordResetToken.create({
    data: {
      organizationId: owner.organizationId,
      userId: owner.id,
      tokenHash: createHash("sha256").update(token).digest("hex"),
      purpose: "QA_CONCURRENT_RESET",
      expiresAt: new Date(Date.now() + 10 * 60 * 1000),
    },
  });

  try {
    const fields = {
      token,
      password: "ConcurrentReset2026!",
      confirmPassword: "ConcurrentReset2026!",
    };
    const responses = await Promise.all([
      action("", "reset-password/resetPasswordAction", fields),
      action("", "reset-password/resetPasswordAction", fields),
    ]);
    const outcomes = responses.map(({ status, json }) => `${status} ${json?.error ?? "ok"}`);

    if (outcomes.filter((outcome) => outcome === "200 ok").length !== 1 || outcomes.every((outcome) => outcome.startsWith("200"))) {
      throw new Error(`Password reset token was not single-use (${outcomes.join(", ")}).`);
    }
    const replay = await action("", "reset-password/resetPasswordAction", fields);
    if (replay.status < 400 || !/invalid or expired/.test(replay.json?.message ?? "")) {
      throw new Error(`A used reset token was accepted or unexplained: HTTP ${replay.status} ${replay.text}`);
    }
  } finally {
    await prisma.user.update({
      where: {
        id: owner.id,
      },
      data: original,
    });
    await prisma.passwordResetToken.deleteMany({
      where: {
        id: resetToken.id,
      },
    });
  }

  console.log("ok atomic password reset token claim");
}

main()
  .catch((error) => {
    console.error(error);
    process.exitCode = 1;
  })
  .finally(async () => {
    await prisma.$disconnect();
  });
