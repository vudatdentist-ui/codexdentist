import { headers } from "next/headers";

/** Keeps the patient's record open when a form on it is answered with a redirect to `path`. */
export async function withOpenRecord(path: string) {
  const referer = (await headers()).get("referer");
  if (!referer || !URL.canParse(referer)) return path;
  const from = new URL(referer);
  const patientId = from.searchParams.get("patientId");
  return patientId && from.pathname === path.split("?")[0] ? `${path}&patientId=${encodeURIComponent(patientId)}` : path;
}
