import { navigateTo, refreshActiveView } from "@/shared/navigation/router";

export type QueryParams = Record<string, string | number | boolean | null | undefined>;

export class SpaApiError extends Error {
  readonly status: number;
  readonly code: string;

  constructor(status: number, code: string, message?: string) {
    super(message || `Request failed (${status} ${code})`);
    this.name = "SpaApiError";
    this.status = status;
    this.code = code;
  }
}

function buildApiUrl(path: string, query?: QueryParams): string {
  const clean = path.startsWith("/") ? path : `/${path}`;
  const versioned = clean.startsWith("/api/v1/") ? clean : `/api/v1${clean}`;
  if (!query) return versioned;

  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(query)) {
    if (value === null || value === undefined || value === "") continue;
    params.set(key, typeof value === "boolean" ? (value ? "true" : "false") : String(value));
  }
  const qs = params.toString();
  return qs ? `${versioned}?${qs}` : versioned;
}

export async function fetchRustJson<T>(path: string, query?: QueryParams): Promise<T> {
  const url = buildApiUrl(path, query);
  const response = await fetch(url, {
    method: "GET",
    credentials: "include",
    cache: "no-store",
    headers: { Accept: "application/json" },
  });

  const text = await response.text();
  let parsed: unknown = null;
  if (text.trim()) {
    try {
      parsed = JSON.parse(text);
    } catch {
      parsed = null;
    }
  }

  if (!response.ok) {
    const errObj = (parsed && typeof parsed === "object" ? parsed : {}) as {
      code?: string;
      error?: string;
      message?: string;
    };
    throw new SpaApiError(
      response.status,
      errObj.code || errObj.error || `http_${response.status}`,
      errObj.message || errObj.error,
    );
  }

  return parsed as T;
}

export type ActionCallResult<T = Record<string, unknown>> =
  | { ok: true; status: number; data: T }
  | { ok: false; status: number; code: string; message?: string; data: unknown };

export async function postRustAction<T = Record<string, unknown>>(
  path: string,
  payload: unknown,
): Promise<ActionCallResult<T>> {
  const url = buildApiUrl(path);
  try {
    const response = await fetch(url, {
      method: "POST",
      credentials: "include",
      headers: {
        "Content-Type": "application/json",
        Accept: "application/json",
      },
      body: JSON.stringify(payload ?? {}),
    });

    const text = await response.text();
    let parsed: unknown = null;
    if (text.trim()) {
      try {
        parsed = JSON.parse(text);
      } catch {
        parsed = null;
      }
    }

    if (response.ok) {
      return { ok: true, status: response.status, data: (parsed ?? {}) as T };
    }

    const errObj = (parsed && typeof parsed === "object" ? parsed : {}) as {
      code?: string;
      error?: string;
      message?: string;
    };
    return {
      ok: false,
      status: response.status,
      code: errObj.code || errObj.error || `http_${response.status}`,
      message: errObj.message || errObj.error,
      data: parsed,
    };
  } catch {
    return {
      ok: false,
      status: 0,
      code: "network_error",
      message: "Network error",
      data: null,
    };
  }
}

async function postRustMultipart<T = Record<string, unknown>>(
  path: string,
  formData: FormData,
): Promise<ActionCallResult<T>> {
  const url = buildApiUrl(path);
  try {
    const response = await fetch(url, {
      method: "POST",
      credentials: "include",
      headers: { Accept: "application/json" },
      body: formData,
    });

    const text = await response.text();
    let parsed: unknown = null;
    if (text.trim()) {
      try {
        parsed = JSON.parse(text);
      } catch {
        parsed = null;
      }
    }

    if (response.ok) {
      return { ok: true, status: response.status, data: (parsed ?? {}) as T };
    }

    const errObj = (parsed && typeof parsed === "object" ? parsed : {}) as {
      code?: string;
      error?: string;
      message?: string;
    };
    return {
      ok: false,
      status: response.status,
      code: errObj.code || errObj.error || `http_${response.status}`,
      message: errObj.message || errObj.error,
      data: parsed,
    };
  } catch {
    return {
      ok: false,
      status: 0,
      code: "network_error",
      message: "Network error",
      data: null,
    };
  }
}

export type FormPayloadOptions = {
  arrayFields?: string[];
  splitFields?: string[];
  booleanFields?: string[];
  numberFields?: string[];
  jsonFields?: string[];
};

export function splitDelimitedList(raw: unknown): string[] {
  if (Array.isArray(raw)) {
    return raw.flatMap((item) => splitDelimitedList(item));
  }
  const str = typeof raw === "string" ? raw : "";
  return str
    .split(/[\n,;]+/)
    .map((part) => part.trim())
    .filter(Boolean);
}

export function formDataToPayload(
  formData: FormData,
  options?: FormPayloadOptions,
): Record<string, unknown> {
  const arraySet = new Set(options?.arrayFields ?? []);
  const splitSet = new Set(options?.splitFields ?? []);
  const boolSet = new Set(options?.booleanFields ?? []);
  const numSet = new Set(options?.numberFields ?? []);
  const jsonSet = new Set(options?.jsonFields ?? []);

  const grouped = new Map<string, FormDataEntryValue[]>();
  for (const [key, value] of formData.entries()) {
    if (value instanceof File) continue; // sent beside the fields, see runFormAction
    const existing = grouped.get(key);
    if (existing) {
      existing.push(value);
    } else {
      grouped.set(key, [value]);
    }
  }

  const out: Record<string, unknown> = {};

  for (const [key, values] of grouped.entries()) {
    const strings = values.map((v) => String(v));

    if (splitSet.has(key)) {
      out[key] = strings.flatMap((s) => splitDelimitedList(s));
      continue;
    }

    if (arraySet.has(key)) {
      out[key] = strings.map((s) => s.trim()).filter(Boolean);
      continue;
    }

    if (boolSet.has(key)) {
      const last = strings[strings.length - 1]?.trim().toLowerCase() ?? "";
      out[key] = last === "true" || last === "on" || last === "1" || last === "yes";
      continue;
    }

    if (numSet.has(key)) {
      const raw = strings[strings.length - 1]?.trim() ?? "";
      if (raw !== "") {
        const parsed = Number(raw);
        if (Number.isFinite(parsed)) {
          out[key] = parsed;
        }
      }
      continue;
    }

    if (jsonSet.has(key)) {
      const raw = strings[strings.length - 1]?.trim() ?? "";
      if (raw) {
        try {
          out[key] = JSON.parse(raw);
        } catch {
          out[key] = raw;
        }
      }
      continue;
    }

    if (strings.length > 1) {
      out[key] = strings;
    } else {
      out[key] = strings[0];
    }
  }

  // Ensure declared array/split fields always exist as arrays, and declared boolean fields default to false
  for (const key of arraySet) {
    if (!(key in out)) out[key] = [];
  }
  for (const key of splitSet) {
    if (!(key in out)) out[key] = [];
  }

  return out;
}

function attachedFiles(formData: FormData): Array<[string, File]> {
  return [...formData.entries()].filter((entry): entry is [string, File] => entry[1] instanceof File && entry[1].size > 0);
}

/** The same fields an action takes as JSON, with the attached files beside them. */
function withPayload(payload: unknown, files: Array<[string, File]>): FormData {
  const form = new FormData();
  form.set("payload", JSON.stringify(payload ?? {}));
  for (const [name, file] of files) form.append(name, file, file.name);
  return form;
}

export function withNotice(
  basePath: string,
  notice: string,
  extra?: Record<string, string | null | undefined>,
): string {
  const params = new URLSearchParams();
  if (notice) params.set("notice", notice);
  if (extra) {
    for (const [k, v] of Object.entries(extra)) {
      if (v) params.set(k, v);
    }
  }
  const qs = params.toString();
  return qs ? `${basePath}?${qs}` : basePath;
}

export function currentPathWithNotice(notice: string, extra?: Record<string, string | null | undefined>): string {
  if (typeof window === "undefined") return withNotice("/", notice, extra);
  const url = new URL(window.location.href);
  url.searchParams.set("notice", notice);
  if (extra) {
    for (const [k, v] of Object.entries(extra)) {
      if (v) url.searchParams.set(k, v);
    }
  }
  return `${url.pathname}?${url.searchParams.toString()}`;
}

const unansweredRequests = new Map<string, string>();

/** One key for one save. Sending the same thing again keeps the key until the server has answered,
 * so a save whose answer got lost is not carried out twice. */
function requestKeyFor(request: string): string {
  const known = unansweredRequests.get(request);
  if (known) return known;
  const key = Array.from(crypto.getRandomValues(new Uint8Array(16)), (byte) => byte.toString(16).padStart(2, "0")).join("");
  unansweredRequests.set(request, key);
  return key;
}

export type RunFormActionOptions<T = Record<string, unknown>> = FormPayloadOptions & {
  buildPayload?: (formData: FormData) => unknown;
  successRedirect?: string | ((data: T, formData: FormData) => string);
  errorRedirect?: string | ((err: { status: number; code: string; message?: string }, formData: FormData) => string);
  /** What to say once saved; a function when it depends on what was sent. */
  successNotice?: string | ((data: T, formData: FormData) => string);
  errorNotice?: string;
  /** Notices for specific HTTP statuses; anything else uses errorNotice. */
  statusNotices?: Partial<Record<number, string>>;
  /** Notices for specific refusals, matched against the server's explanation. */
  messageNotices?: ReadonlyArray<readonly [RegExp, string]>;
  basePath?: string;
  /** Money is recorded once, also when the save is sent again. */
  once?: boolean;
};

/** The browser clears a form once its action ends, saved or not; a refused save keeps what was typed. */
function keepRefusedInput() {
  if (typeof document === "undefined") return;
  const keep = (event: Event) => {
    event.preventDefault();
    stop();
  };
  const stop = () => {
    document.removeEventListener("reset", keep, true);
    window.clearTimeout(timeout);
  };
  const timeout = window.setTimeout(stop, 1000);
  document.addEventListener("reset", keep, true);
}

/** Resolves to whether the action was accepted. */
export async function runFormAction<T = Record<string, unknown>>(
  actionPath: string,
  formData?: FormData,
  options?: RunFormActionOptions<T>,
): Promise<boolean> {
  const payload = options?.buildPayload
    ? options.buildPayload(formData ?? new FormData())
    : formData
      ? formDataToPayload(formData, options)
      : {};

  const files = formData ? attachedFiles(formData) : [];
  const request = `${actionPath} ${JSON.stringify(payload)}`;
  const body = options?.once ? { ...(payload as object), requestKey: requestKeyFor(request) } : payload;
  const result = files.length > 0
    ? await postRustMultipart<T>(actionPath, withPayload(body, files))
    : await postRustAction<T>(actionPath, body);
  // 0 and the 5xx answers leave open whether the server saved it.
  if (result.status > 0 && result.status < 500) unansweredRequests.delete(request);

  if (result.ok) {
    if (options?.successRedirect) {
      const target =
        typeof options.successRedirect === "function"
          ? options.successRedirect(result.data, formData ?? new FormData())
          : options.successRedirect;
      navigateTo(target, { replace: false, refresh: true });
      return true;
    }
    if (options?.successNotice) {
      const base = options.basePath;
      const notice =
        typeof options.successNotice === "function"
          ? options.successNotice(result.data, formData ?? new FormData())
          : options.successNotice;
      const target = base ? withNotice(base, notice) : currentPathWithNotice(notice);
      navigateTo(target, { replace: false, refresh: true });
      return true;
    }
    refreshActiveView();
    return true;
  }

  keepRefusedInput();

  if (result.status === 401) {
    const next = typeof window !== "undefined" ? `${window.location.pathname}${window.location.search}` : "/dashboard";
    navigateTo(`/login?next=${encodeURIComponent(next)}`, { replace: true });
    return false;
  }

  if (options?.errorRedirect) {
    const target =
      typeof options.errorRedirect === "function"
        ? options.errorRedirect(result, formData ?? new FormData())
        : options.errorRedirect;
    navigateTo(target, { replace: true, refresh: false });
    return false;
  }

  const refusal = options?.messageNotices?.find(([pattern]) => pattern.test(result.message ?? ""))?.[1];
  const notice = refusal || options?.statusNotices?.[result.status] || options?.errorNotice || result.code || "action-failed";
  const target = options?.basePath
    ? withNotice(options.basePath, notice)
    : currentPathWithNotice(notice);
  navigateTo(target, { replace: true, refresh: false });
  return false;
}

const LEGACY_API_PREFIXES = [
  "/api/integrations/",
  "/api/lab/",
  "/api/sterilization/",
  "/api/odontogram-assets/",
];

let fetchShimInstalled = false;

export function installLegacyApiFetchShim() {
  if (fetchShimInstalled || typeof window === "undefined") return;
  fetchShimInstalled = true;

  const originalFetch = window.fetch.bind(window);
  window.fetch = (input: RequestInfo | URL, init?: RequestInit) => {
    let urlStr: string | null = null;
    if (typeof input === "string") {
      urlStr = input;
    } else if (input instanceof URL) {
      urlStr = input.pathname + input.search;
    }

    if (urlStr && !urlStr.startsWith("/api/v1/")) {
      for (const prefix of LEGACY_API_PREFIXES) {
        if (urlStr.startsWith(prefix)) {
          const rewritten = `/api/v1${urlStr.slice("/api".length)}`;
          return originalFetch(rewritten, {
            credentials: "include",
            ...init,
          });
        }
      }
    }

    return originalFetch(input, init);
  };
}
