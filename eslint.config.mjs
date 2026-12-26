import hooks from "eslint-plugin-react-hooks";
import tseslint from "typescript-eslint";

// app (spa) -> workspaces -> features -> domains -> shared. `components`, `modules` and
// `lib` predate the layers; like every screen they reach the server through spa/actions.
const serverOnly = ["node:*", "pg", "@prisma/*", "nodemailer", "@aws-sdk/*"];
const inside = (...folders) => folders.flatMap((folder) => [`@/${folder}`, `@/${folder}/**`, `**/../${folder}/**`]);
const exceptActions = ["@/spa/*", "@/spa/*/**", "**/../spa/**", "!@/spa/actions", "!@/spa/actions/**"];
const layer = (folder, group) => ({
  files: [`src/${folder}/**/*.{ts,tsx}`],
  rules: {
    "no-restricted-imports": ["error", {
      patterns: [{ group: [...serverOnly, ...group], message: "This layer may not depend on that one (docs/PROJECT_CONTEXT.md)." }],
    }],
  },
});

export default tseslint.config(
  { ignores: ["dist/**", "output/**", "public/**", "rust-api/**", "storage/**"] },
  { linterOptions: { reportUnusedDisableDirectives: "error" } },
  {
    files: ["src/**/*.{ts,tsx}"],
    extends: [tseslint.configs.base],
    plugins: { "react-hooks": hooks },
    rules: {
      "react-hooks/rules-of-hooks": "error",
      "react-hooks/exhaustive-deps": "error",
      "@typescript-eslint/no-explicit-any": "error",
      "@typescript-eslint/no-unused-vars": ["error", { argsIgnorePattern: "^_", varsIgnorePattern: "^_", ignoreRestSiblings: true }],
      "no-console": ["error", { allow: ["warn", "error", "info"] }],
      "no-debugger": "error",
      "no-empty": "error",
      "no-unreachable": "error",
      "no-constant-condition": ["error", { checkLoops: false }],
      "no-self-assign": "error",
      "no-dupe-else-if": "error",
      "no-duplicate-case": "error",
      "no-unsafe-finally": "error",
      "prefer-const": "error",
      eqeqeq: ["error", "smart"],
    },
  },
  layer("spa", []),
  ...["components", "modules", "lib", "workspaces"].map((folder) => layer(folder, exceptActions)),
  layer("features", inside("spa", "workspaces", "modules", "components", "lib")),
  layer("domains", ["react", "react-dom", ...inside("spa", "workspaces", "modules", "components", "lib", "features")]),
  layer("shared", inside("spa", "workspaces", "modules", "components", "lib", "features", "domains")),
);
