import "server-only";

import { fetchRustWorkspace, type RustApiQuery } from "@/lib/rust-api/client";
import { isRustModuleEnabled, rustApiBaseUrl } from "@/lib/rust-api/config";

export async function loadWorkspaceWithRustFlag<T>(
  moduleKey: string,
  apiPath: string,
  query: RustApiQuery,
  fallback: () => Promise<T>,
): Promise<T> {
  if (!isRustModuleEnabled(moduleKey) || !rustApiBaseUrl()) {
    return fallback();
  }

  const remote = await fetchRustWorkspace<T>(apiPath, query);
  if (remote === null) {
    return fallback();
  }

  return remote;
}
