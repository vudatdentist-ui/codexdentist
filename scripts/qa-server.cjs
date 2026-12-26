// Starts the production server against a disposable database for one browser test.
const { spawn } = require('node:child_process'), path = require('node:path'), fs = require('node:fs');

const binary = path.resolve(process.env.API_BINARY ?? 'rust-api/target/release/codexdentist-api');

exports.startServer = async ({ port, databaseUrl, storage, log, env }) => {
  if (!fs.existsSync(binary)) throw Error('Build the server first, or name it in API_BINARY.');
  if (!fs.existsSync('dist/index.html')) throw Error('Run npm run build:spa first.');
  const base = `http://127.0.0.1:${port}`;
  const app = spawn(binary, [], { stdio: ['ignore', log, log], windowsHide: true, env: { ...process.env, NODE_ENV: 'test', DATABASE_URL: databaseUrl,
    BIND_ADDR: `127.0.0.1:${port}`, APP_BASE_URL: base, SESSION_COOKIE_SECURE: 'false', AUTH_SECRET: 'synthetic-browser-test-secret-at-least-32-characters',
    STATIC_UI_DIR: path.resolve('dist'), MIGRATIONS_DIR: path.resolve('prisma/migrations'), PATIENT_FILE_STORAGE_DRIVER: 'local',
    PATIENT_FILE_STORAGE_DIR: storage, LOCAL_UPLOAD_DIR: storage, ...env } });
  for (let attempt = 0; attempt < 100; attempt++) {
    if (app.exitCode !== null) throw Error('The server stopped while starting; see its log.');
    if (await fetch(`${base}/api/v1/readiness`, { signal: AbortSignal.timeout(1000) }).then(({ ok }) => ok, () => false)) return app;
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  app.kill();
  throw Error('The server did not become ready.');
};
