import "server-only";

import http from "node:http";
import https from "node:https";
import { cookies, headers } from "next/headers";
import {
  rustApiBaseUrl,
  rustApiShadowFallbackEnabled,
  rustApiTimeoutMs,
} from "@/lib/rust-api/config";

const SESSION_COOKIE_NAME = "codexdentist_session";
const MAX_RESPONSE_BYTES = 25 * 1024 * 1024;
const SAFE_ERROR_CODE_RE = /^[a-z0-9][a-z0-9._-]{0,63}$/i;

export type RustApiQuery = Record<string, string | boolean | null | undefined>;

export class RustApiError extends Error {
  readonly status: number;
  readonly code: string;
  readonly path: string;

  constructor(status: number, code: string, path: string) {
    const safeCode = SAFE_ERROR_CODE_RE.test(code) ? code : `http_${status}`;
    super(`Rust API request failed (${status} ${safeCode})`);
    this.name = "RustApiError";
    this.status = status;
    this.code = safeCode;
    this.path = path;
  }
}

export function buildRustApiUrl(baseUrl: string, path: string, query?: RustApiQuery): URL {
  const cleanPath = path.startsWith("/") ? path : `/${path}`;
  const versionedPath = cleanPath.startsWith("/api/v1/") ? cleanPath : `/api/v1${cleanPath}`;
  const url = new URL(`${baseUrl.replace(/\/+$/, "")}${versionedPath}`);

  if (query) {
    for (const [key, value] of Object.entries(query)) {
      if (value === null || value === undefined) continue;
      url.searchParams.set(key, typeof value === "boolean" ? (value ? "true" : "false") : value);
    }
  }

  return url;
}

function sanitizeHeaderValue(value: string | null | undefined): string | null {
  if (!value) return null;
  const trimmed = value.trim();
  if (!trimmed || /[\r\n]/.test(trimmed)) return null;
  return trimmed;
}

function deriveOriginFromHost(host: string, protoHeader: string | null): string {
  const normalizedHost = host.toLowerCase().replace(/:\d+$/, "");
  const isLocal =
    normalizedHost === "localhost" ||
    normalizedHost === "127.0.0.1" ||
    normalizedHost.endsWith(".localhost");
  const rawProto = protoHeader?.split(",")[0]?.trim().toLowerCase();
  const proto = rawProto === "http" || rawProto === "https" ? rawProto : isLocal ? "http" : "https";
  return `${proto}://${host}`;
}

async function buildForwardHeaders(includeOrigin: boolean): Promise<Record<string, string>> {
  const [cookieStore, headerStore] = await Promise.all([cookies(), headers()]);
  const forwarded: Record<string, string> = {
    accept: "application/json",
    "cache-control": "no-store",
  };

  const sessionToken = sanitizeHeaderValue(cookieStore.get(SESSION_COOKIE_NAME)?.value);
  if (sessionToken) {
    forwarded.cookie = `${SESSION_COOKIE_NAME}=${sessionToken}`;
  }

  const rawForwardedHost = headerStore.get("x-forwarded-host")?.split(",")[0];
  const host = sanitizeHeaderValue(rawForwardedHost) ?? sanitizeHeaderValue(headerStore.get("host"));
  if (host) {
    forwarded.host = host;
    forwarded["x-forwarded-host"] = host;
  }

  if (includeOrigin) {
    const incomingOrigin = sanitizeHeaderValue(headerStore.get("origin"));
    if (incomingOrigin) {
      forwarded.origin = incomingOrigin;
    } else if (host) {
      forwarded.origin = deriveOriginFromHost(host, headerStore.get("x-forwarded-proto"));
    }
  }

  return forwarded;
}

function extractSafeErrorCode(bodyText: string, status: number): string {
  if (bodyText) {
    try {
      const parsed = JSON.parse(bodyText) as { code?: unknown };
      if (typeof parsed?.code === "string" && SAFE_ERROR_CODE_RE.test(parsed.code)) {
        return parsed.code;
      }
    } catch {
      // Never leak raw non-JSON body content into errors.
    }
  }
  return `http_${status}`;
}

async function executeRustRequest(options: {
  url: URL;
  method: "GET" | "POST";
  headers: Record<string, string>;
  body?: string;
  timeoutMs: number;
  logicalPath: string;
}): Promise<{ status: number; bodyText: string }> {
  const { url, method, headers: reqHeaders, body, timeoutMs, logicalPath } = options;
  const transport = url.protocol === "https:" ? https : http;
  const requestHeaders: Record<string, string> = { ...reqHeaders };

  if (body !== undefined) {
    requestHeaders["content-type"] = "application/json";
    requestHeaders["content-length"] = String(Buffer.byteLength(body, "utf8"));
  }

  return new Promise((resolve, reject) => {
    let settled = false;
    const finish = (fn: () => void) => {
      if (settled) return;
      settled = true;
      fn();
    };

    const reqOptions: https.RequestOptions = {
      protocol: url.protocol,
      hostname: url.hostname,
      port: url.port ? Number(url.port) : undefined,
      path: `${url.pathname}${url.search}`,
      method,
      headers: requestHeaders,
      ...(url.protocol === "https:" ? { servername: url.hostname } : {}),
    };

    const req = transport.request(reqOptions, (res) => {
      const chunks: Buffer[] = [];
      let totalBytes = 0;

      res.on("data", (chunk: Buffer) => {
        totalBytes += chunk.length;
        if (totalBytes > MAX_RESPONSE_BYTES) {
          req.destroy();
          finish(() => reject(new RustApiError(502, "response_too_large", logicalPath)));
          return;
        }
        chunks.push(chunk);
      });

      res.on("end", () => {
        const status = res.statusCode ?? 502;
        const bodyText = Buffer.concat(chunks).toString("utf8");
        finish(() => resolve({ status, bodyText }));
      });

      res.on("error", () => {
        finish(() => reject(new RustApiError(502, "upstream_stream_error", logicalPath)));
      });
    });

    req.setTimeout(timeoutMs, () => {
      req.destroy();
      finish(() => reject(new RustApiError(504, "timeout", logicalPath)));
    });

    req.on("error", () => {
      finish(() => reject(new RustApiError(502, "network_error", logicalPath)));
    });

    if (body !== undefined) {
      req.write(body);
    }
    req.end();
  });
}

export async function fetchRustWorkspace<T>(
  path: string,
  query?: RustApiQuery,
): Promise<T | null> {
  const baseUrl = rustApiBaseUrl();
  if (!baseUrl) {
    return null;
  }

  const normalizedPath = path.startsWith("/") ? path : `/${path}`;
  const url = buildRustApiUrl(baseUrl, normalizedPath, query);
  const timeoutMs = rustApiTimeoutMs();
  const shadowFallback = rustApiShadowFallbackEnabled();

  try {
    const forwardHeaders = await buildForwardHeaders(false);
    const { status, bodyText } = await executeRustRequest({
      url,
      method: "GET",
      headers: forwardHeaders,
      timeoutMs,
      logicalPath: normalizedPath,
    });

    if (status === 200) {
      try {
        return JSON.parse(bodyText) as T;
      } catch {
        throw new RustApiError(502, "invalid_json", normalizedPath);
      }
    }

    const code = extractSafeErrorCode(bodyText, status);
    throw new RustApiError(status, code, normalizedPath);
  } catch (error) {
    if (shadowFallback) {
      return null;
    }
    if (error instanceof RustApiError) {
      throw error;
    }
    throw new RustApiError(502, "network_error", normalizedPath);
  }
}

export async function callRustAction<T>(path: string, payload: unknown): Promise<T> {
  const normalizedPath = path.startsWith("/") ? path : `/${path}`;
  const baseUrl = rustApiBaseUrl();
  if (!baseUrl) {
    throw new RustApiError(503, "rust_api_unconfigured", normalizedPath);
  }

  const url = buildRustApiUrl(baseUrl, normalizedPath);
  const timeoutMs = rustApiTimeoutMs();
  const forwardHeaders = await buildForwardHeaders(true);
  const body = JSON.stringify(payload ?? {});

  const { status, bodyText } = await executeRustRequest({
    url,
    method: "POST",
    headers: forwardHeaders,
    body,
    timeoutMs,
    logicalPath: normalizedPath,
  });

  if (status >= 200 && status < 300) {
    if (status === 204 || !bodyText.trim()) {
      return undefined as T;
    }
    try {
      return JSON.parse(bodyText) as T;
    } catch {
      throw new RustApiError(502, "invalid_json", normalizedPath);
    }
  }

  const code = extractSafeErrorCode(bodyText, status);
  throw new RustApiError(status, code, normalizedPath);
}
