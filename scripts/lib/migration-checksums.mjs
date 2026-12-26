import { createHash } from "node:crypto";

// The first bytes of this migration had mixed line endings; the SQL is the same.
// `rust-api/src/migrate.rs` accepts exactly the same pair.
const firstSourceCommission = {
  name: "20260516090000_source_commission",
  applied: "578975509b6eede77797d42ece4d3f93ee5635c8b218abb4894b7191537efae7",
  current: "d31229374b52e7a29228b90fe34afbb9d664a9acdee31c530a3a3288f068ba9b",
};

export function migrationChecksumMatches(name, bytes, applied) {
  const current = createHash("sha256").update(bytes).digest("hex");
  return applied === current || (name === firstSourceCommission.name &&
    applied === firstSourceCommission.applied && current === firstSourceCommission.current);
}
