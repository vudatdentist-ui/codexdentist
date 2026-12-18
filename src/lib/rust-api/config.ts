const LOOPBACK_HOSTS = new Set(["127.0.0.1", "localhost", "::1", "[::1]"]);

export const RUST_API_WAVES: Readonly<Record<string, readonly string[]>> = {
  "wave-a": [
    "dashboard",
    "reports",
    "patients",
    "schedule",
    "services",
    "task-inbox",
    "staff-directory",
  ],
  "wave-b": [
    "clinical",
    "treatment",
    "journey",
    "patient-files",
    "pharmacy",
    "forms",
  ],
  "wave-c": [
    "billing",
    "accounting",
    "inventory",
    "staff",
    "employee-app",
  ],
  "wave-e": [
    "crm",
    "learning",
    "community",
    "patient-app",
    "settings",
  ],
};

const DEFAULT_TIMEOUT_MS = 10_000;
const MIN_TIMEOUT_MS = 500;
const MAX_TIMEOUT_MS = 60_000;

export function rustApiBaseUrl(rawUrl?: string): string | null {
  const candidate = (rawUrl ?? process.env.CODEX_RUST_API_URL ?? "").trim();
  if (!candidate) {
    return null;
  }

  let parsed: URL;
  try {
    parsed = new URL(candidate);
  } catch {
    return null;
  }

  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    return null;
  }

  if (parsed.username || parsed.password || parsed.search || parsed.hash) {
    return null;
  }

  const hostname = parsed.hostname.toLowerCase();
  if (!hostname) {
    return null;
  }

  if (parsed.protocol === "http:" && !LOOPBACK_HOSTS.has(hostname)) {
    return null;
  }

  const trimmedPath = parsed.pathname.replace(/\/+$/, "");
  return trimmedPath && trimmedPath !== "/" ? `${parsed.origin}${trimmedPath}` : parsed.origin;
}

export function parseRustApiModules(rawModules?: string): Set<string> {
  const raw = (rawModules ?? process.env.CODEX_RUST_API_MODULES ?? "").trim();
  const enabled = new Set<string>();
  if (!raw) {
    return enabled;
  }

  for (const part of raw.split(",")) {
    const token = part.trim().toLowerCase();
    if (!token) continue;
    if (token === "all" || token === "*") {
      enabled.add("*");
      continue;
    }
    const waveModules = RUST_API_WAVES[token];
    if (waveModules) {
      for (const moduleKey of waveModules) {
        enabled.add(moduleKey);
      }
      continue;
    }
    enabled.add(token);
  }

  return enabled;
}

export function isRustModuleEnabled(moduleKey: string, rawModules?: string): boolean {
  const normalized = moduleKey.trim().toLowerCase();
  if (!normalized) {
    return false;
  }
  const enabled = parseRustApiModules(rawModules);
  return enabled.has("*") || enabled.has(normalized);
}

export function rustApiTimeoutMs(rawTimeout?: string): number {
  const raw = (rawTimeout ?? process.env.CODEX_RUST_API_TIMEOUT_MS ?? "").trim();
  if (!raw) {
    return DEFAULT_TIMEOUT_MS;
  }
  const parsed = Number.parseInt(raw, 10);
  if (!Number.isFinite(parsed) || parsed <= 0) {
    return DEFAULT_TIMEOUT_MS;
  }
  return Math.min(Math.max(parsed, MIN_TIMEOUT_MS), MAX_TIMEOUT_MS);
}

export function rustApiShadowFallbackEnabled(rawFlag?: string): boolean {
  const raw = (rawFlag ?? process.env.CODEX_RUST_API_SHADOW_FALLBACK ?? "").trim().toLowerCase();
  return raw === "true";
}
