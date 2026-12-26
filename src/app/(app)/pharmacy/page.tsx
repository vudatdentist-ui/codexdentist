import { AppViewPage } from "../view-page";

export default async function PharmacyPage({
  searchParams,
}: {
  searchParams?: Promise<{ patientId?: string }>;
}) {
  const params = await searchParams;

  return <AppViewPage view="pharmacy" journeyPatientId={params?.patientId} />;
}
