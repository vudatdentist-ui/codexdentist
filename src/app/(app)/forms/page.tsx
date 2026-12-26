import { AppViewPage } from "../view-page";

export default async function FormsPage({
  searchParams,
}: {
  searchParams?: Promise<{ patientId?: string }>;
}) {
  const params = await searchParams;

  return <AppViewPage view="forms" journeyPatientId={params?.patientId} />;
}
