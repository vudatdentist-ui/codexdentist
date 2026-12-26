import { fetchRustJson, postRustAction } from "../api";

export type Passkey = { id: string; created: string };

type Options = { options: { publicKey: PublicKeyCredentialRequestOptionsJSON } };
export function supported() {
  return typeof PublicKeyCredential !== "undefined" &&
    typeof PublicKeyCredential.parseCreationOptionsFromJSON === "function" &&
    typeof PublicKeyCredential.parseRequestOptionsFromJSON === "function" &&
    typeof PublicKeyCredential.prototype.toJSON === "function";
}

export async function withPasskey<T>(path: string, payload: Record<string, unknown>) {
  const result = await postRustAction<T>(path, payload);
  if (result.ok || result.code !== "passkey_required") return result;
  if (!supported()) throw new Error("unsupported");
  const { options } = result.data as Options;
  const publicKey = PublicKeyCredential.parseRequestOptionsFromJSON(options.publicKey);
  const assertion = await navigator.credentials.get({ publicKey });
  if (!(assertion instanceof PublicKeyCredential)) throw new Error("cancelled");
  return postRustAction<T>(path, { ...payload, assertion: assertion.toJSON() });
}

export async function changePasskey(password: string, id?: string) {
  const start = await withPasskey<{ options: { publicKey: PublicKeyCredentialCreationOptionsJSON } }>(
    id ? "/auth/passkeys/remove" : "/auth/passkeys/register/start", { password, id },
  );
  if (!start.ok || id) return start;
  const publicKey = PublicKeyCredential.parseCreationOptionsFromJSON(start.data.options.publicKey);
  const key = await navigator.credentials.create({ publicKey });
  if (!(key instanceof PublicKeyCredential)) throw new Error("cancelled");
  return postRustAction("/auth/passkeys/register/finish", key.toJSON());
}

export async function listPasskeys() {
  return (await fetchRustJson<{ keys: Passkey[] }>("/auth/passkeys")).keys;
}
