ALTER TABLE "Patient" ADD COLUMN "reminderEmail" TEXT;
CREATE INDEX "Appointment_confirmed_reminders" ON "Appointment" ("startsAt") WHERE status = 'CONFIRMED';
CREATE UNIQUE INDEX "Notification_reminder_occurrence" ON "Notification" ("organizationId", ("metadata"->>'appointmentId'), ("metadata"->>'occurrence'))
WHERE "templateKey" = 'APPOINTMENT_REMINDER' AND "metadata"->>'source' = 'confirmed-24h-v1';
