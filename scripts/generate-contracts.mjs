#!/usr/bin/env node
import { mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const ROLES = [
  "OWNER",
  "AREA_MANAGER",
  "CLINIC_MANAGER",
  "DENTIST",
  "HYGIENIST",
  "FRONT_DESK",
  "BILLING",
  "PATIENT",
];

const WORKSPACE_METADATA = {
  getDashboardWorkspace: { key: "dashboard", wave: "A", view: "dashboard" },
  getReportsWorkspace: { key: "reports", wave: "A", view: "reports" },
  getPatientWorkspace: { key: "patients", wave: "A", view: "patients" },
  getScheduleWorkspace: { key: "schedule", wave: "A", view: "schedule" },
  getServicesWorkspace: { key: "services", wave: "A", view: "services" },
  getTaskInboxWorkspace: { key: "task-inbox", wave: "A", view: null },
  getStaffDirectory: { key: "staff-directory", wave: "A", view: null },
  getClinicalWorkspace: { key: "clinical", wave: "B", view: "clinical" },
  getTreatmentWorkspace: { key: "treatment", wave: "B", view: "treatment" },
  getJourneyRecordsWorkspace: { key: "journey", wave: "B", view: "journey" },
  getPatientFilesWorkspace: { key: "patient-files", wave: "B", view: "journey" },
  getPharmacyWorkspace: { key: "pharmacy", wave: "B", view: "pharmacy" },
  getFormsWorkspace: { key: "forms", wave: "B", view: "forms" },
  getBillingWorkspace: { key: "billing", wave: "C", view: "billing" },
  getAccountingWorkspace: { key: "accounting", wave: "C", view: "accounting" },
  getInventoryWorkspace: { key: "inventory", wave: "C", view: "inventory" },
  getStaffPayrollWorkspace: { key: "staff", wave: "C", view: "staff" },
  getCrmWorkspace: { key: "crm", wave: "E", view: "crm" },
  getLearningWorkspace: { key: "learning", wave: "E", view: "learning" },
  getCommunityWorkspace: { key: "community", wave: "E", view: "community" },
  getPatientPortalWorkspace: { key: "patient-app", wave: "E", view: "patient-app" },
  getSettingsWorkspace: { key: "settings", wave: "E", view: "settings" },
};

const QUERY_PARAM_SPECS = {
  patientId: { type: "string", description: "Optional patient identifier to scope workspace records." },
  periodMonth: { type: "string", description: "Accounting period month (YYYY-MM)." },
  clinicId: { type: "string", description: "Optional clinic identifier filter." },
  from: { type: "string", description: "Inclusive start date filter (YYYY-MM-DD)." },
  to: { type: "string", description: "Inclusive end date filter (YYYY-MM-DD)." },
  includeAmountDue: { type: "boolean", description: "Whether to include computed amount-due balances." },
  scope: { type: "string", description: "Workspace scope modifier (e.g. all, today, self)." },
};

const ACTION_WAVE_BY_MODULE = {
  patients: "B",
  schedule: "B",
  clinical: "B",
  journey: "B",
  "journey-odontogram": "B",
  "journey-treatment": "B",
  "patient-files": "B",
  pharmacy: "B",
  forms: "B",
  services: "B",
  billing: "C",
  accounting: "C",
  inventory: "C",
  staff: "C",
  "employee-app": "C",
  app: "E",
  dashboard: "E",
  notifications: "E",
  crm: "E",
  learning: "E",
  community: "E",
  "patient-app": "E",
  settings: "E",
  login: "E",
  "reset-password": "E",
  demo: "E",
  setup: "E",
  signup: "E",
};

function normalizePath(p) {
  return p.replaceAll("\\", "/");
}

function readUtf8(rootDir, relPath) {
  return readFileSync(join(rootDir, relPath), "utf8").replace(/\r\n/g, "\n");
}

function walkFiles(dir, predicate, out = []) {
  const entries = readdirSync(dir).sort();
  for (const name of entries) {
    const full = join(dir, name);
    const st = statSync(full);
    if (st.isDirectory()) {
      if (name === "node_modules" || name === ".next") continue;
      walkFiles(full, predicate, out);
    } else if (predicate(full, name)) {
      out.push(full);
    }
  }
  return out;
}

function findMatchingBrace(text, openIndex) {
  let depth = 0;
  let state = "code"; // code | single | double | template | lineComment | blockComment
  for (let i = openIndex; i < text.length; i++) {
    const ch = text[i];
    const next = text[i + 1];
    if (state === "lineComment") {
      if (ch === "\n") state = "code";
      continue;
    }
    if (state === "blockComment") {
      if (ch === "*" && next === "/") {
        state = "code";
        i++;
      }
      continue;
    }
    if (state === "single") {
      if (ch === "\\") {
        i++;
      } else if (ch === "'") {
        state = "code";
      }
      continue;
    }
    if (state === "double") {
      if (ch === "\\") {
        i++;
      } else if (ch === '"') {
        state = "code";
      }
      continue;
    }
    if (state === "template") {
      if (ch === "\\") {
        i++;
      } else if (ch === "`") {
        state = "code";
      }
      continue;
    }
    if (ch === "/" && next === "/") {
      state = "lineComment";
      i++;
      continue;
    }
    if (ch === "/" && next === "*") {
      state = "blockComment";
      i++;
      continue;
    }
    if (ch === "'") {
      state = "single";
      continue;
    }
    if (ch === '"') {
      state = "double";
      continue;
    }
    if (ch === "`") {
      state = "template";
      continue;
    }
    if (ch === "{") {
      depth++;
    } else if (ch === "}") {
      depth--;
      if (depth === 0) return i;
    }
  }
  return text.length - 1;
}

function findMatchingParen(text, openIndex) {
  let depth = 0;
  let state = "code";
  for (let i = openIndex; i < text.length; i++) {
    const ch = text[i];
    const next = text[i + 1];
    if (state === "lineComment") {
      if (ch === "\n") state = "code";
      continue;
    }
    if (state === "blockComment") {
      if (ch === "*" && next === "/") {
        state = "code";
        i++;
      }
      continue;
    }
    if (state === "single") {
      if (ch === "\\") i++;
      else if (ch === "'") state = "code";
      continue;
    }
    if (state === "double") {
      if (ch === "\\") i++;
      else if (ch === '"') state = "code";
      continue;
    }
    if (state === "template") {
      if (ch === "\\") i++;
      else if (ch === "`") state = "code";
      continue;
    }
    if (ch === "/" && next === "/") {
      state = "lineComment";
      i++;
      continue;
    }
    if (ch === "/" && next === "*") {
      state = "blockComment";
      i++;
      continue;
    }
    if (ch === "'") {
      state = "single";
      continue;
    }
    if (ch === '"') {
      state = "double";
      continue;
    }
    if (ch === "`") {
      state = "template";
      continue;
    }
    if (ch === "(") depth++;
    else if (ch === ")") {
      depth--;
      if (depth === 0) return i;
    }
  }
  return text.length - 1;
}

function extractFunctionBodies(text) {
  const functions = new Map();
  const declRe = /(?:export\s+)?async\s+function\s+([A-Za-z0-9_]+)\s*\(/g;
  let match;
  while ((match = declRe.exec(text)) !== null) {
    const isExported = match[0].startsWith("export");
    const name = match[1];
    const parenOpen = text.indexOf("(", match.index);
    const parenClose = findMatchingParen(text, parenOpen);
    const braceOpen = text.indexOf("{", parenClose);
    if (braceOpen === -1) continue;
    const braceClose = findMatchingBrace(text, braceOpen);
    const body = text.slice(braceOpen, braceClose + 1);
    functions.set(name, { name, isExported, body });
  }
  return functions;
}

function detectPermissionChecks(body, allFunctions = new Map(), visited = new Set()) {
  const found = new Set();

  for (const m of body.matchAll(/\brequireViewSession\s*\(\s*["']([^"']+)["']\s*\)/g)) {
    found.add(`requireViewSession:${m[1]}`);
  }
  if (/\brequireViewSession\s*\(/.test(body) && ![...found].some((x) => x.startsWith("requireViewSession:"))) {
    found.add("requireViewSession");
  }
  for (const m of body.matchAll(/\brequireAction\s*\([^,]+,\s*["']([^"']+)["']\s*\)/g)) {
    found.add(`requireAction:${m[1]}`);
  }
  for (const m of body.matchAll(/\bcanPerformAction\s*\([^,]+,\s*["']([^"']+)["']\s*\)/g)) {
    found.add(`canPerformAction:${m[1]}`);
  }
  if (/\bhasAnyRole\s*\(/.test(body)) {
    found.add("hasAnyRole");
  }
  if (/\brequireSession\s*\(/.test(body)) {
    found.add("requireSession");
  }

  for (const [helperName, helper] of allFunctions.entries()) {
    if (helper.isExported || visited.has(helperName)) continue;
    const callPattern = new RegExp(`\\b${helperName}\\s*\\(`);
    if (callPattern.test(body)) {
      visited.add(helperName);
      for (const perm of detectPermissionChecks(helper.body, allFunctions, visited)) {
        found.add(perm);
      }
    }
  }

  return [...found].sort();
}

function extractWorkspaces(rootDir) {
  const relPath = "src/app/(app)/view-page.tsx";
  const text = readUtf8(rootDir, relPath);
  const importRe = /import\s*\{([^}]+)\}\s*from\s*["'](@\/lib\/[^"']+)["']/g;
  const workspaces = [];

  let match;
  while ((match = importRe.exec(text)) !== null) {
    const specifiers = match[1]
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    const sourceModule = `${match[2].replace(/^@\//, "src/")}.ts`;
    for (const spec of specifiers) {
      if (!/^get(?:[A-Za-z0-9]+Workspace|StaffDirectory)$/.test(spec)) continue;
      const meta = WORKSPACE_METADATA[spec];
      if (!meta) {
        throw new Error(`Unmapped workspace loader in ${relPath}: ${spec}`);
      }
      const queryParams = detectWorkspaceQueryParams(text, spec);
      workspaces.push({
        key: meta.key,
        loader: spec,
        method: "GET",
        path: `/api/v1/workspaces/${meta.key}`,
        source: sourceModule,
        view: meta.view,
        wave: meta.wave,
        queryParams,
      });
    }
  }

  workspaces.sort((a, b) => a.key.localeCompare(b.key));
  return workspaces;
}

function detectWorkspaceQueryParams(viewPageText, loaderName) {
  const params = new Set();
  const callRe = new RegExp(`\\b${loaderName}\\s*\\(`, "g");
  let match;
  while ((match = callRe.exec(viewPageText)) !== null) {
    const open = viewPageText.indexOf("(", match.index);
    const close = findMatchingParen(viewPageText, open);
    const args = viewPageText.slice(open + 1, close);
    if (args.includes("journeyScope") || args.includes("patientId")) params.add("patientId");
    if (args.includes("periodMonth")) params.add("periodMonth");
    if (args.includes("clinicId")) params.add("clinicId");
    if (args.includes("from:") || args.includes("reportsFrom")) params.add("from");
    if (args.includes("to:") || args.includes("reportsTo")) params.add("to");
    if (args.includes("includeAmountDue")) params.add("includeAmountDue");
    if (args.includes("scope:")) params.add("scope");
  }
  return [...params].sort();
}

function moduleNameForActionFile(relPath) {
  const norm = normalizePath(relPath);
  if (norm === "src/app/(app)/actions.ts") return "app";
  const appMatch = norm.match(/^src\/app\/\([^)]+\)\/([^/]+)\/([^/]+)\.ts$/);
  if (appMatch) {
    const [, dir, fileStem] = appMatch;
    if (fileStem === "actions") return dir;
    const suffix = fileStem.replace(/-actions$/, "");
    return `${dir}-${suffix}`;
  }
  const topMatch = norm.match(/^src\/app\/([^/]+)\/actions\.ts$/);
  if (topMatch) return topMatch[1];
  throw new Error(`Cannot derive module name for server action file: ${norm}`);
}

function extractActions(rootDir) {
  const srcDir = join(rootDir, "src");
  const files = walkFiles(srcDir, (full) => full.endsWith(".ts") || full.endsWith(".tsx"));
  const actions = [];

  for (const full of files) {
    const rel = normalizePath(relative(rootDir, full));
    const text = readFileSync(full, "utf8").replace(/\r\n/g, "\n");
    if (!/^\s*["']use server["']\s*;?/m.test(text)) continue;

    const moduleName = moduleNameForActionFile(rel);
    const wave = ACTION_WAVE_BY_MODULE[moduleName] ?? "E";
    const functions = extractFunctionBodies(text);

    for (const fn of functions.values()) {
      if (!fn.isExported) continue;
      const permissions = detectPermissionChecks(fn.body, functions);
      actions.push({
        module: moduleName,
        name: fn.name,
        method: "POST",
        path: `/api/v1/actions/${moduleName}/${fn.name}`,
        source: rel,
        wave,
        permissions,
      });
    }
  }

  actions.sort((a, b) => a.path.localeCompare(b.path));
  return actions;
}

function inferRouteWave(kind, routePath) {
  if (routePath === "/api/v1/health" || routePath === "/api/v1/readiness") return "A";
  if (routePath.startsWith("/api/v1/odontogram-assets/")) return "A";
  if (routePath.startsWith("/api/v1/reports/")) return "A";
  if (routePath.startsWith("/api/v1/jobs/") || routePath.startsWith("/api/v1/integrations/")) return "D";
  if (
    routePath.startsWith("/api/v1/lab/") ||
    routePath.startsWith("/api/v1/sterilization/") ||
    routePath.startsWith("/api/v1/patient-files/")
  ) {
    return "B";
  }
  if (
    routePath.startsWith("/api/v1/billing/") ||
    routePath.startsWith("/api/v1/accounting-attachments/") ||
    routePath.startsWith("/api/v1/staff/payroll")
  ) {
    return "C";
  }
  return kind === "api" ? "D" : "E";
}

function extractRoutes(rootDir) {
  const appDir = join(rootDir, "src/app");
  const files = walkFiles(appDir, (_full, name) => name === "route.ts");
  const routes = [];

  for (const full of files) {
    const rel = normalizePath(relative(rootDir, full));
    const text = readFileSync(full, "utf8").replace(/\r\n/g, "\n");
    const methods = [
      ...new Set(
        [...text.matchAll(/export\s+(?:async\s+)?function\s+(GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS)\b/g)].map(
          (m) => m[1],
        ),
      ),
    ];
    const kind = rel.startsWith("src/app/api/") ? "api" : "binary";
    const subPath = rel
      .replace(/^src\/app\/api\//, "")
      .replace(/^src\/app\/\([^)]+\)\//, "")
      .replace(/\/route\.ts$/, "")
      .replace(/\[([^\]]+)\]/g, "{$1}");
    const legacyPath = rel
      .replace(/^src\/app/, "")
      .replace(/\/\([^)]+\)/g, "")
      .replace(/\/route\.ts$/, "")
      .replace(/\[([^\]]+)\]/g, "{$1}");
    const v1Path = `/api/v1/${subPath}`;
    const permissions = detectPermissionChecks(text);

    routes.push({
      kind,
      path: v1Path,
      legacyPath,
      methods,
      source: rel,
      wave: inferRouteWave(kind, v1Path),
      permissions,
    });
  }

  routes.sort((a, b) => a.path.localeCompare(b.path));
  return routes;
}

function parseRoleRecord(text, constName) {
  const startMatch = text.match(new RegExp(`const\\s+${constName}\\s*:[^=]+=\\s*\\{`));
  if (!startMatch) {
    throw new Error(`Could not locate ${constName}`);
  }
  const openBrace = text.indexOf("{", startMatch.index);
  const closeBrace = findMatchingBrace(text, openBrace);
  const block = text.slice(openBrace + 1, closeBrace);
  const entries = [];
  const entryRe = /(?:"([^"]+)"|'([^']+)'|([A-Za-z0-9_-]+))\s*:\s*\[([^\]]*)\]/g;
  let match;
  while ((match = entryRe.exec(block)) !== null) {
    const key = match[1] ?? match[2] ?? match[3];
    const roles = [...match[4].matchAll(/["']([A-Z_]+)["']/g)].map((m) => m[1]);
    entries.push({ key, roles });
  }
  return entries;
}

function extractPermissions(rootDir) {
  const viewText = readUtf8(rootDir, "src/lib/permissions.ts");
  const actionText = readUtf8(rootDir, "src/lib/actions/permissions.ts");
  const views = parseRoleRecord(viewText, "viewAccess");
  const actions = parseRoleRecord(actionText, "actionRoles");
  return { views, actions };
}

function yamlStr(value) {
  if (value === null || value === undefined) return "null";
  const str = String(value);
  if (/^[A-Za-z0-9_./:-]+$/.test(str) && !/^(true|false|null|yes|no|on|off|~|\d+(\.\d+)?)$/i.test(str)) {
    return str;
  }
  return JSON.stringify(str);
}

function renderPermissionsCsv({ views, actions }) {
  const lines = [`kind,key,${ROLES.join(",")}`];
  for (const row of views) {
    const allowed = new Set(row.roles);
    lines.push(`view,${row.key},${ROLES.map((r) => (allowed.has(r) ? "1" : "0")).join(",")}`);
  }
  for (const row of actions) {
    const allowed = new Set(row.roles);
    lines.push(`action,${row.key},${ROLES.map((r) => (allowed.has(r) ? "1" : "0")).join(",")}`);
  }
  return `${lines.join("\n")}\n`;
}

function renderRegistryYaml({ workspaces, actions, routes }) {
  const apiRoutes = routes.filter((r) => r.kind === "api");
  const binaryRoutes = routes.filter((r) => r.kind === "binary");
  const lines = [
    "# Auto-generated by scripts/generate-contracts.mjs. Do not edit manually.",
    "version: 1",
    "summary:",
    `  workspaces: ${workspaces.length}`,
    `  actions: ${actions.length}`,
    `  api_routes: ${apiRoutes.length}`,
    `  binary_routes: ${binaryRoutes.length}`,
    `  total_routes: ${routes.length}`,
    "workspaces:",
  ];

  for (const ws of workspaces) {
    lines.push(`  - key: ${yamlStr(ws.key)}`);
    lines.push(`    loader: ${yamlStr(ws.loader)}`);
    lines.push(`    method: ${ws.method}`);
    lines.push(`    path: ${yamlStr(ws.path)}`);
    lines.push(`    source: ${yamlStr(ws.source)}`);
    lines.push(`    view: ${ws.view ? yamlStr(ws.view) : "null"}`);
    lines.push(`    wave: ${ws.wave}`);
    if (ws.queryParams.length === 0) {
      lines.push("    query_params: []");
    } else {
      lines.push("    query_params:");
      for (const param of ws.queryParams) {
        lines.push(`      - ${yamlStr(param)}`);
      }
    }
  }

  lines.push("actions:");
  for (const action of actions) {
    lines.push(`  - module: ${yamlStr(action.module)}`);
    lines.push(`    name: ${yamlStr(action.name)}`);
    lines.push(`    method: ${action.method}`);
    lines.push(`    path: ${yamlStr(action.path)}`);
    lines.push(`    source: ${yamlStr(action.source)}`);
    lines.push(`    wave: ${action.wave}`);
    if (action.permissions.length === 0) {
      lines.push("    permissions: []");
    } else {
      lines.push("    permissions:");
      for (const perm of action.permissions) {
        lines.push(`      - ${yamlStr(perm)}`);
      }
    }
  }

  lines.push("routes:");
  for (const route of routes) {
    lines.push(`  - kind: ${route.kind}`);
    lines.push(`    path: ${yamlStr(route.path)}`);
    lines.push(`    legacy_path: ${yamlStr(route.legacyPath)}`);
    lines.push(`    methods: [${route.methods.join(", ")}]`);
    lines.push(`    source: ${yamlStr(route.source)}`);
    lines.push(`    wave: ${route.wave}`);
    if (route.permissions.length === 0) {
      lines.push("    permissions: []");
    } else {
      lines.push("    permissions:");
      for (const perm of route.permissions) {
        lines.push(`      - ${yamlStr(perm)}`);
      }
    }
  }

  return `${lines.join("\n")}\n`;
}

function pathParamNames(routePath) {
  return [...routePath.matchAll(/\{([^}]+)\}/g)].map((m) => m[1]);
}

function renderOpenApiYaml({ workspaces, actions, routes }) {
  const lines = [
    "# Auto-generated by scripts/generate-contracts.mjs. Do not edit manually.",
    'openapi: "3.1.0"',
    "info:",
    '  title: "Codexdentist API v1"',
    '  version: "1.0.0"',
    "  description: >-",
    "    Machine-extracted Strangler API contract for Codexdentist (/api/v1).",
    "    All error responses use ApiError ({ error, code }) and follow a strict no-PHI policy:",
    "    responses must never include patient names, phone numbers, national IDs, emails, clinical notes, or session tokens.",
    "servers:",
    "  - url: /",
    "components:",
    "  securitySchemes:",
    "    sessionCookie:",
    "      type: apiKey",
    "      in: cookie",
    "      name: codexdentist_session",
    "  schemas:",
    "    ApiError:",
    "      type: object",
    "      description: >-",
    "        Standard error envelope. Strict no-PHI policy: error and code must contain only",
    "        machine-safe diagnostics and must never echo patient PII/PHI or credentials.",
    "      required:",
    "        - error",
    "        - code",
    "      properties:",
    "        error:",
    "          type: string",
    "        code:",
    "          type: string",
    "    HealthResponse:",
    "      type: object",
    "      required:",
    "        - status",
    "      properties:",
    "        status:",
    "          type: string",
    "    ReadinessResponse:",
    "      type: object",
    "      required:",
    "        - status",
    "        - database",
    "      properties:",
    "        status:",
    "          type: string",
    "        database:",
    "          type: string",
    "    LoginRequest:",
    "      type: object",
    "      required:",
    "        - email",
    "        - password",
    "      properties:",
    "        email:",
    "          type: string",
    "          format: email",
    "        password:",
    "          type: string",
    "          format: password",
    "    SwitchClinicRequest:",
    "      type: object",
    "      properties:",
    "        clinicId:",
    "          type: [string, \"null\"]",
    "    AuthSessionResponse:",
    "      type: object",
    "      properties:",
    "        userId:",
    "          type: string",
    "        organizationId:",
    "          type: string",
    "        activeClinicId:",
    "          type: [string, \"null\"]",
    "        role:",
    "          type: string",
    "        roles:",
    "          type: array",
    "          items:",
    "            type: string",
    "    WorkspacePayload:",
    "      type: object",
    "      additionalProperties: true",
    "    ActionPayload:",
    "      type: object",
    "      additionalProperties: true",
    "    ActionResult:",
    "      type: object",
    "      additionalProperties: true",
    "  responses:",
    "    ErrorResponse:",
    '      description: "Structured no-PHI error response"',
    "      content:",
    "        application/json:",
    "          schema:",
    '            $ref: "#/components/schemas/ApiError"',
    "paths:",
  ];

  // 1. Health & Readiness
  lines.push(
    "  /api/v1/health:",
    "    get:",
    '      operationId: "getHealth"',
    "      tags: [system]",
    "      x-wave: A",
    '      summary: "Liveness check"',
    "      responses:",
    '        "200":',
    '          description: "Service is alive"',
    "          content:",
    "            application/json:",
    "              schema:",
    '                $ref: "#/components/schemas/HealthResponse"',
    '        "500":',
    '          $ref: "#/components/responses/ErrorResponse"',
    "  /api/v1/readiness:",
    "    get:",
    '      operationId: "getReadiness"',
    "      tags: [system]",
    "      x-wave: A",
    '      summary: "Readiness check (database and core dependencies)"',
    "      responses:",
    '        "200":',
    '          description: "Service is ready"',
    "          content:",
    "            application/json:",
    "              schema:",
    '                $ref: "#/components/schemas/ReadinessResponse"',
    '        "503":',
    '          $ref: "#/components/responses/ErrorResponse"',
  );

  // 2. Auth endpoints
  lines.push(
    "  /api/v1/auth/login:",
    "    post:",
    '      operationId: "authLogin"',
    "      tags: [auth]",
    "      x-wave: E",
    '      summary: "Authenticate user and issue codexdentist_session cookie"',
    "      requestBody:",
    "        required: true",
    "        content:",
    "          application/json:",
    "            schema:",
    '              $ref: "#/components/schemas/LoginRequest"',
    "      responses:",
    '        "200":',
    '          description: "Authenticated session"',
    "          content:",
    "            application/json:",
    "              schema:",
    '                $ref: "#/components/schemas/AuthSessionResponse"',
    '        "401":',
    '          $ref: "#/components/responses/ErrorResponse"',
    "  /api/v1/auth/logout:",
    "    post:",
    '      operationId: "authLogout"',
    "      tags: [auth]",
    "      x-wave: E",
    "      security:",
    "        - sessionCookie: []",
    '      summary: "Revoke active session and clear codexdentist_session cookie"',
    "      responses:",
    '        "200":',
    '          description: "Session cleared"',
    '        "401":',
    '          $ref: "#/components/responses/ErrorResponse"',
    "  /api/v1/auth/me:",
    "    get:",
    '      operationId: "authMe"',
    "      tags: [auth]",
    "      x-wave: E",
    "      security:",
    "        - sessionCookie: []",
    '      summary: "Return current authenticated session"',
    "      responses:",
    '        "200":',
    '          description: "Current session"',
    "          content:",
    "            application/json:",
    "              schema:",
    '                $ref: "#/components/schemas/AuthSessionResponse"',
    '        "401":',
    '          $ref: "#/components/responses/ErrorResponse"',
    "  /api/v1/auth/switch-clinic:",
    "    post:",
    '      operationId: "authSwitchClinic"',
    "      tags: [auth]",
    "      x-wave: E",
    "      security:",
    "        - sessionCookie: []",
    '      summary: "Switch active clinic scope for current session"',
    "      requestBody:",
    "        required: true",
    "        content:",
    "          application/json:",
    "            schema:",
    '              $ref: "#/components/schemas/SwitchClinicRequest"',
    "      responses:",
    '        "200":',
    '          description: "Updated session"',
    "          content:",
    "            application/json:",
    "              schema:",
    '                $ref: "#/components/schemas/AuthSessionResponse"',
    '        "401":',
    '          $ref: "#/components/responses/ErrorResponse"',
    '        "403":',
    '          $ref: "#/components/responses/ErrorResponse"',
  );

  // 3. Generic workspace path
  lines.push(
    "  /api/v1/workspaces/{view}:",
    "    get:",
    '      operationId: "getWorkspaceByView"',
    "      tags: [workspaces]",
    "      x-wave: A",
    "      security:",
    "        - sessionCookie: []",
    '      summary: "Fetch workspace payload by view key"',
    "      parameters:",
    "        - name: view",
    "          in: path",
    "          required: true",
    "          schema:",
    "            type: string",
    "            enum:",
  );
  for (const ws of workspaces) {
    lines.push(`              - ${yamlStr(ws.key)}`);
  }
  for (const [paramName, spec] of Object.entries(QUERY_PARAM_SPECS)) {
    lines.push(
      `        - name: ${paramName}`,
      "          in: query",
      "          required: false",
      `          description: ${yamlStr(spec.description)}`,
      "          schema:",
      `            type: ${spec.type}`,
    );
  }
  lines.push(
    "      responses:",
    '        "200":',
    '          description: "Workspace data"',
    "          content:",
    "            application/json:",
    "              schema:",
    '                $ref: "#/components/schemas/WorkspacePayload"',
    '        "401":',
    '          $ref: "#/components/responses/ErrorResponse"',
    '        "403":',
    '          $ref: "#/components/responses/ErrorResponse"',
  );

  // 4. Specific workspace paths (22)
  for (const ws of workspaces) {
    lines.push(
      `  ${ws.path}:`,
      "    get:",
      `      operationId: ${yamlStr(ws.loader)}`,
      "      tags: [workspaces]",
      `      x-wave: ${ws.wave}`,
      `      x-source: ${yamlStr(ws.source)}`,
      "      security:",
      "        - sessionCookie: []",
      `      summary: ${yamlStr(`Workspace loader ${ws.loader}`)}`,
    );
    if (ws.queryParams.length > 0) {
      lines.push("      parameters:");
      for (const paramName of ws.queryParams) {
        const spec = QUERY_PARAM_SPECS[paramName] ?? { type: "string", description: `Query parameter ${paramName}.` };
        lines.push(
          `        - name: ${paramName}`,
          "          in: query",
          "          required: false",
          `          description: ${yamlStr(spec.description)}`,
          "          schema:",
          `            type: ${spec.type}`,
        );
      }
    }
    lines.push(
      "      responses:",
      '        "200":',
      '          description: "Workspace data"',
      "          content:",
      "            application/json:",
      "              schema:",
      '                $ref: "#/components/schemas/WorkspacePayload"',
      '        "401":',
      '          $ref: "#/components/responses/ErrorResponse"',
      '        "403":',
      '          $ref: "#/components/responses/ErrorResponse"',
    );
  }

  // 5. Server Action endpoints (128)
  for (const action of actions) {
    const isPublicAction = ["login", "reset-password", "demo", "setup", "signup"].includes(action.module);
    const opId = `action_${action.module.replace(/[^A-Za-z0-9]/g, "_")}_${action.name}`;
    lines.push(
      `  ${action.path}:`,
      "    post:",
      `      operationId: ${yamlStr(opId)}`,
      `      tags: [${yamlStr(`actions:${action.module}`)}]`,
      `      x-wave: ${action.wave}`,
      `      x-source: ${yamlStr(action.source)}`,
    );
    if (!isPublicAction) {
      lines.push("      security:", "        - sessionCookie: []");
    }
    lines.push(
      `      summary: ${yamlStr(`Server action ${action.module}.${action.name}`)}`,
      "      requestBody:",
      "        required: false",
      "        content:",
      "          application/json:",
      "            schema:",
      '              $ref: "#/components/schemas/ActionPayload"',
      "      responses:",
      '        "200":',
      '          description: "Action succeeded"',
      "          content:",
      "            application/json:",
      "              schema:",
      '                $ref: "#/components/schemas/ActionResult"',
      '        "400":',
      '          $ref: "#/components/responses/ErrorResponse"',
      '        "401":',
      '          $ref: "#/components/responses/ErrorResponse"',
      '        "403":',
      '          $ref: "#/components/responses/ErrorResponse"',
    );
  }

  // 6. Remaining API routes + Binary/Export routes (excluding /api/v1/health & /api/v1/readiness already emitted)
  for (const route of routes) {
    if (route.path === "/api/v1/health" || route.path === "/api/v1/readiness") continue;
    const params = pathParamNames(route.path);
    const isPublicAsset = route.path.startsWith("/api/v1/odontogram-assets/");
    lines.push(`  ${route.path}:`);
    for (const method of route.methods) {
      const lower = method.toLowerCase();
      const opSlug = route.path.replace(/^\/api\/v1\//, "").replace(/[^A-Za-z0-9]+/g, "_").replace(/^_|_$/g, "");
      lines.push(
        `    ${lower}:`,
        `      operationId: ${yamlStr(`${lower}_${opSlug}`)}`,
        `      tags: [${route.kind === "binary" ? "exports" : "routes"}]`,
        `      x-wave: ${route.wave}`,
        `      x-source: ${yamlStr(route.source)}`,
      );
      if (!isPublicAsset) {
        lines.push("      security:", "        - sessionCookie: []");
      }
      lines.push(`      summary: ${yamlStr(`${method} ${route.legacyPath}`)}`);
      if (params.length > 0) {
        lines.push("      parameters:");
        for (const p of params) {
          lines.push(
            `        - name: ${p}`,
            "          in: path",
            "          required: true",
            "          schema:",
            "            type: string",
          );
        }
      }
      if (method === "POST" || method === "PUT" || method === "PATCH") {
        lines.push(
          "      requestBody:",
          "        required: false",
          "        content:",
          "          application/json:",
          "            schema:",
          '              $ref: "#/components/schemas/ActionPayload"',
        );
      }
      lines.push("      responses:", '        "200":');
      if (route.kind === "binary" || isPublicAsset) {
        lines.push(
          '          description: "Binary or file export response"',
          "          content:",
          "            application/octet-stream:",
          "              schema:",
          "                type: string",
          "                format: binary",
        );
      } else {
        lines.push(
          '          description: "JSON response"',
          "          content:",
          "            application/json:",
          "              schema:",
          '                $ref: "#/components/schemas/ActionResult"',
        );
      }
      lines.push(
        '        "401":',
        '          $ref: "#/components/responses/ErrorResponse"',
        '        "403":',
        '          $ref: "#/components/responses/ErrorResponse"',
      );
    }
  }

  return `${lines.join("\n")}\n`;
}

export function buildContracts(rootDir) {
  const workspaces = extractWorkspaces(rootDir);
  const actions = extractActions(rootDir);
  const routes = extractRoutes(rootDir);
  const permissions = extractPermissions(rootDir);

  return {
    summary: {
      workspaces: workspaces.length,
      actions: actions.length,
      apiRoutes: routes.filter((r) => r.kind === "api").length,
      binaryRoutes: routes.filter((r) => r.kind === "binary").length,
      permissionViews: permissions.views.length,
      permissionActions: permissions.actions.length,
    },
    files: {
      "contracts/registry.yaml": renderRegistryYaml({ workspaces, actions, routes }),
      "contracts/permissions.csv": renderPermissionsCsv(permissions),
      "contracts/openapi.yaml": renderOpenApiYaml({ workspaces, actions, routes }),
    },
  };
}

export function writeContracts(rootDir) {
  const result = buildContracts(rootDir);
  for (const [relPath, content] of Object.entries(result.files)) {
    const fullPath = join(rootDir, relPath);
    mkdirSync(dirname(fullPath), { recursive: true });
    writeFileSync(fullPath, content, "utf8");
  }
  return result;
}

const isMain = process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href;
if (isMain) {
  const rootDir = resolve(dirname(fileURLToPath(import.meta.url)), "..");
  const { summary } = writeContracts(rootDir);
  console.log(
    `Generated contracts: ${summary.workspaces} workspaces, ${summary.actions} actions, ${summary.apiRoutes} api routes, ${summary.binaryRoutes} binary routes, ${summary.permissionViews} view permissions, ${summary.permissionActions} action permissions.`,
  );
}
