import path from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

const rootDir = path.dirname(fileURLToPath(import.meta.url));
const r = (...segments: string[]) => path.resolve(rootDir, ...segments);

export default defineConfig({
  plugins: [react()],
  publicDir: "public",
  define: {
    "process.env.NODE_ENV": JSON.stringify(process.env.NODE_ENV ?? "production"),
    "process.env.NEXT_PUBLIC_SOURCE_REPOSITORY_URL": JSON.stringify(
      process.env.NEXT_PUBLIC_SOURCE_REPOSITORY_URL ?? "",
    ),
    "process.env.NEXT_PUBLIC_APP_ROOT_DOMAIN": JSON.stringify(
      process.env.NEXT_PUBLIC_APP_ROOT_DOMAIN ?? "codexdentist.com",
    ),
  },
  resolve: {
    alias: [
      // Next.js compatibility shims
      { find: /^next\/link$/, replacement: r("src/spa/shims/next-link.tsx") },
      { find: /^next\/navigation$/, replacement: r("src/spa/shims/next-navigation.tsx") },
      { find: /^next\/dynamic$/, replacement: r("src/spa/shims/next-dynamic.tsx") },
      { find: /^next\/image$/, replacement: r("src/spa/shims/next-image.tsx") },
      { find: /^next\/cache$/, replacement: r("src/spa/shims/next-cache.ts") },
      { find: /^server-only$/, replacement: r("src/spa/shims/server-only.ts") },

      // Client-side Rust API action adapters (exact match before @/ alias)
      { find: /^@\/app\/\(app\)\/actions$/, replacement: r("src/spa/actions/app.ts") },
      { find: /^@\/app\/\(app\)\/accounting\/actions$/, replacement: r("src/spa/actions/accounting.ts") },
      { find: /^@\/app\/\(app\)\/billing\/actions$/, replacement: r("src/spa/actions/billing.ts") },
      { find: /^@\/app\/\(app\)\/clinical\/actions$/, replacement: r("src/spa/actions/clinical.ts") },
      { find: /^@\/app\/\(app\)\/community\/actions$/, replacement: r("src/spa/actions/community.ts") },
      { find: /^@\/app\/\(app\)\/crm\/actions$/, replacement: r("src/spa/actions/crm.ts") },
      { find: /^@\/app\/\(app\)\/dashboard\/actions$/, replacement: r("src/spa/actions/dashboard.ts") },
      { find: /^@\/app\/\(app\)\/employee-app\/actions$/, replacement: r("src/spa/actions/employee-app.ts") },
      { find: /^@\/app\/\(app\)\/forms\/actions$/, replacement: r("src/spa/actions/forms.ts") },
      { find: /^@\/app\/\(app\)\/inventory\/actions$/, replacement: r("src/spa/actions/inventory.ts") },
      { find: /^@\/app\/\(app\)\/journey\/actions$/, replacement: r("src/spa/actions/journey.ts") },
      { find: /^@\/app\/\(app\)\/journey\/odontogram-actions$/, replacement: r("src/spa/actions/journey-odontogram.ts") },
      { find: /^@\/app\/\(app\)\/journey\/treatment-actions$/, replacement: r("src/spa/actions/journey-treatment.ts") },
      { find: /^@\/app\/\(app\)\/learning\/actions$/, replacement: r("src/spa/actions/learning.ts") },
      { find: /^@\/app\/\(app\)\/notifications\/actions$/, replacement: r("src/spa/actions/notifications.ts") },
      { find: /^@\/app\/\(app\)\/patient-app\/actions$/, replacement: r("src/spa/actions/patient-app.ts") },
      { find: /^@\/app\/\(app\)\/patient-files\/actions$/, replacement: r("src/spa/actions/patient-files.ts") },
      { find: /^@\/app\/\(app\)\/patients\/actions$/, replacement: r("src/spa/actions/patients.ts") },
      { find: /^@\/app\/\(app\)\/pharmacy\/actions$/, replacement: r("src/spa/actions/pharmacy.ts") },
      { find: /^@\/app\/\(app\)\/schedule\/actions$/, replacement: r("src/spa/actions/schedule.ts") },
      { find: /^@\/app\/\(app\)\/services\/actions$/, replacement: r("src/spa/actions/services.ts") },
      { find: /^@\/app\/\(app\)\/settings\/actions$/, replacement: r("src/spa/actions/settings.ts") },
      { find: /^@\/app\/\(app\)\/staff\/actions$/, replacement: r("src/spa/actions/staff.ts") },
      { find: /^@\/app\/\(auth\)\/login\/actions$/, replacement: r("src/spa/actions/login.ts") },
      { find: /^@\/app\/\(auth\)\/reset-password\/actions$/, replacement: r("src/spa/actions/reset-password.ts") },
      { find: /^@\/app\/demo\/actions$/, replacement: r("src/spa/actions/demo.ts") },
      { find: /^@\/app\/setup\/actions$/, replacement: r("src/spa/actions/setup.ts") },
      { find: /^@\/app\/signup\/actions$/, replacement: r("src/spa/actions/signup.ts") },

      // Standard @/ path alias
      { find: /^@\/(.*)/, replacement: `${r("src")}/$1` },
    ],
  },
  server: {
    port: 5173,
    proxy: {
      "/api": {
        target: process.env.RUST_API_URL || "http://127.0.0.1:4100",
        changeOrigin: true,
      },
    },
  },
  build: {
    outDir: "dist",
    emptyOutDir: true,
    sourcemap: false,
    rollupOptions: {
      input: r("index.html"),
    },
  },
});
