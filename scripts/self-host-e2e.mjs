// The self-host installer from nothing: install, first clinic from another address on the
// network, backup, loss, restore, update. Needs Docker and a checkout without .env.selfhost.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { existsSync, readdirSync } from "node:fs";
import { networkInterfaces } from "node:os";

assert.ok(!existsSync(".env.selfhost"), "This would write into an existing self-host installation.");
const lan = Object.values(networkInterfaces()).flat().find((address) => address.family === "IPv4" && !address.internal)?.address;
assert.ok(lan, "This check needs an address other than loopback.");
const port = process.env.CODEXDENTIST_PORT ?? "3000";
process.env.TEST_BASE_URL = `http://${lan}:${port}`;
const { act, action, call, tryLogin, workspace } = await import("./api-client.mjs");

// Not spawnSync: connections to a container these commands replace must be seen to close.
const run = async (command, args) => {
  const [status] = await once(spawn(command, args, { stdio: "inherit" }), "close");
  assert.equal(status, 0, `${command} ${args.join(" ")}`);
};
const cli = (...args) => run("node", ["scripts/codexdentist.mjs", ...args]);
const compose = (...args) => run("docker", ["compose", "--env-file", ".env.selfhost", "-f", "compose.selfhost.yml", ...args]);

await cli("install");
const password = "Self-Host-2026!";
const setup = { organizationName: "Nha khoa Tự Cài", clinicName: "Cơ sở 1", city: "Hà Nội", address: "1 Phố Thử", ownerFullName: "Chủ Phòng Khám", ownerEmail: "owner@self-host.test", password, passwordConfirmation: password };
assert.equal((await call("/setup")).status, 200);
const foreign = await call("/api/v1/actions/setup/completeFirstRunSetupAction", { method: "POST", body: setup, headers: { origin: "http://elsewhere.example" } });
assert.equal(foreign.status, 403, "another site cannot set the server up");
const { clinicId } = await act(undefined, "setup/completeFirstRunSetupAction", setup);
assert.ok((await action(undefined, "setup/completeFirstRunSetupAction", setup)).status >= 400, "setup works once");
let { cookie } = await tryLogin(setup.ownerEmail, password);
assert.ok(cookie, "the owner signs in from the network");

await act(cookie, "patients/createPatientAction", { fullName: "Bệnh nhân Sao Lưu", phone: "0901234567", dateOfBirth: "1990-01-02", clinicId });
const patients = async () => (await workspace(cookie, "patients")).json.patients;
const [patient] = await patients();
const form = new FormData();
form.set("patientId", patient.id);
form.set("title", "Giấy tờ");
form.set("file", new Blob(["%PDF-1.7\nself-host\n%%EOF\n"], { type: "application/pdf" }), "giay-to.pdf");
const { fileId } = await act(cookie, "patient-files/uploadPatientFileAction", form);
const file = async () => (await call(`/patient-files/${fileId}`, { cookie })).text;
const stored = await file();
assert.match(stored, /self-host/);

await cli("backup");
const backup = `backups/${readdirSync("backups").filter((name) => name.startsWith("codexdentist-")).sort().at(-1)}`;
await act(cookie, "patients/createPatientAction", { fullName: "Sau bản sao lưu", phone: "0901234568", dateOfBirth: "1991-01-02", clinicId });
await compose("exec", "-T", "app", "sh", "-c", "find /data/patient-files -type f -delete");
assert.equal((await patients()).length, 2);
await cli("restore", backup, "--confirm");
await cli("doctor");
({ cookie } = await tryLogin(setup.ownerEmail, password));
assert.deepEqual((await patients()).map((row) => row.id), [patient.id], "exactly the saved patients are back");
assert.equal(await file(), stored, "the saved file is back");

await cli("update");
await cli("start");
({ cookie } = await tryLogin(setup.ownerEmail, password));
assert.equal(await file(), stored);
assert.equal((await call("/api/v1/readiness")).status, 200);
console.log("Self-host installation passed.");
