import pg from "pg";

const DATABASE_URL = process.env.DATABASE_URL;
const RUST_API_URL = (process.env.RUST_API_URL || "http://127.0.0.1:8080").replace(/\/$/, "");

if (!DATABASE_URL) {
  throw new Error("DATABASE_URL is required for G6 reconciliation check.");
}

// 1. Verify Rust API health & readiness
const healthRes = await fetch(`${RUST_API_URL}/api/v1/health`);
if (!healthRes.ok) {
  throw new Error(`Rust API /health failed: HTTP ${healthRes.status}`);
}
const readinessRes = await fetch(`${RUST_API_URL}/api/v1/readiness`);
if (!readinessRes.ok) {
  throw new Error(`Rust API /readiness failed: HTTP ${readinessRes.status}`);
}
const readiness = await readinessRes.json();
if (readiness.status !== "ok") {
  throw new Error(`Rust API /readiness reported non-ok status: ${JSON.stringify(readiness)}`);
}

// 2. Database financial & operational invariant reconciliation
const pool = new pg.Pool({ connectionString: DATABASE_URL });
try {
  const checks = [
    [
      "negative_patient_credit_balances",
      `SELECT COUNT(*)::int AS cnt FROM "PatientCreditBalance" WHERE "balanceAmount" < 0`,
    ],
    [
      "negative_inventory_on_hand",
      `SELECT COUNT(*)::int AS cnt FROM "InventoryItem" WHERE "onHandQuantity" < 0`,
    ],
    [
      "invalid_invoice_paid_bounds",
      `SELECT COUNT(*)::int AS cnt FROM "Invoice" WHERE "paidAmount" < 0 OR ("status" <> 'VOID' AND "paidAmount" > "amount")`,
    ],
    [
      "non_positive_receipt_allocations",
      `SELECT COUNT(*)::int AS cnt FROM "ReceiptAllocation" WHERE "amount" <= 0`,
    ],
    [
      "unfinished_prisma_migrations",
      `SELECT COUNT(*)::int AS cnt FROM "_prisma_migrations" WHERE "finished_at" IS NULL OR "rolled_back_at" IS NOT NULL`,
    ],
  ];

  const report = {
    rustReadiness: readiness.status,
    appliedMigrations: readiness.appliedMigrations,
    invariants: {},
  };

  let failures = 0;
  for (const [name, sql] of checks) {
    const res = await pool.query(sql);
    const count = res.rows[0]?.cnt ?? 0;
    report.invariants[name] = count;
    if (count > 0) {
      failures++;
      console.error(`ROLLBACK TRIGGER BREACHED: ${name} = ${count}`);
    }
  }

  console.log("=== G6 RECONCILIATION & INVARIANT CHECK ===");
  console.log(JSON.stringify(report, null, 2));

  if (failures > 0) {
    process.exit(1);
  }
} finally {
  await pool.end();
}
