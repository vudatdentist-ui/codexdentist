import path from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

const rootDir = path.dirname(fileURLToPath(import.meta.url));
const r = (...segments: string[]) => path.resolve(rootDir, ...segments);

// Start the server with APP_BASE_URL=http://127.0.0.1:5173, or it refuses to save.
const server = { target: process.env.RUST_API_URL || "http://127.0.0.1:8080" };

export default defineConfig({
  plugins: [react()],
  publicDir: "public",
  define: {
    "process.env.NODE_ENV": JSON.stringify(process.env.NODE_ENV ?? "production"),
  },
  resolve: {
    alias: [{ find: /^@\/(.*)/, replacement: `${r("src")}/$1` }],
  },
  server: {
    host: "127.0.0.1",
    port: 5173,
    proxy: {
      // The API, then the downloads that live beside the screens.
      "^/(api|patient-files|accounting-attachments|learning-assets|staff-avatars)/": server,
      "^/(billing|reports)/export$": server,
      "^/(settings/source-commission|staff/payroll|staff/payroll-policy)-export$": server,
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
