use crate::db::generate_id;
use crate::error::ApiResult;
use time::PrimitiveDateTime;
use tokio_postgres::Transaction;

struct DefaultAccountingCategory {
    code: &'static str,
    name: &'static str,
    name_en: &'static str,
    kind: &'static str,
    target_percent: Option<i64>,
    warning_percent: Option<i64>,
    sort_order: i32,
}

const DEFAULT_ACCOUNTING_CATEGORIES: &[DefaultAccountingCategory] = &[
    DefaultAccountingCategory {
        code: "COLLECTIONS",
        name: "Tiền thu bệnh nhân",
        name_en: "Patient collections",
        kind: "INCOME",
        target_percent: None,
        warning_percent: None,
        sort_order: 10,
    },
    DefaultAccountingCategory {
        code: "MANUAL_INCOME",
        name: "Thu khác",
        name_en: "Other income",
        kind: "INCOME",
        target_percent: None,
        warning_percent: None,
        sort_order: 20,
    },
    DefaultAccountingCategory {
        code: "INTERNAL_TRANSFER",
        name: "Chuyển khoản nội bộ",
        name_en: "Internal transfer",
        kind: "TRANSFER",
        target_percent: None,
        warning_percent: None,
        sort_order: 30,
    },
    DefaultAccountingCategory {
        code: "CLINICAL_PAYROLL",
        name: "Lương chuyên môn",
        name_en: "Clinical payroll",
        kind: "EXPENSE",
        target_percent: Some(2200),
        warning_percent: Some(2800),
        sort_order: 110,
    },
    DefaultAccountingCategory {
        code: "OPS_PAYROLL",
        name: "Lương vận hành",
        name_en: "Operations payroll",
        kind: "EXPENSE",
        target_percent: Some(1800),
        warning_percent: Some(2300),
        sort_order: 120,
    },
    DefaultAccountingCategory {
        code: "BENEFITS_TAX",
        name: "BHXH, phúc lợi, thuế nhân sự",
        name_en: "Benefits and payroll tax",
        kind: "EXPENSE",
        target_percent: Some(400),
        warning_percent: Some(600),
        sort_order: 130,
    },
    DefaultAccountingCategory {
        code: "SUPPLIES",
        name: "Vật tư tiêu hao",
        name_en: "Dental supplies",
        kind: "EXPENSE",
        target_percent: Some(700),
        warning_percent: Some(900),
        sort_order: 210,
    },
    DefaultAccountingCategory {
        code: "LAB",
        name: "Lab / labo",
        name_en: "Lab fees",
        kind: "EXPENSE",
        target_percent: Some(800),
        warning_percent: Some(1200),
        sort_order: 220,
    },
    DefaultAccountingCategory {
        code: "MARKETING",
        name: "Marketing / nguồn khách",
        name_en: "Marketing and acquisition",
        kind: "EXPENSE",
        target_percent: Some(600),
        warning_percent: Some(1000),
        sort_order: 310,
    },
    DefaultAccountingCategory {
        code: "FACILITY",
        name: "Mặt bằng, điện nước",
        name_en: "Facility and utilities",
        kind: "EXPENSE",
        target_percent: Some(900),
        warning_percent: Some(1300),
        sort_order: 410,
    },
    DefaultAccountingCategory {
        code: "EQUIPMENT",
        name: "Thiết bị, bảo trì, khấu hao",
        name_en: "Equipment and maintenance",
        kind: "EXPENSE",
        target_percent: Some(700),
        warning_percent: Some(1000),
        sort_order: 420,
    },
    DefaultAccountingCategory {
        code: "SOFTWARE_ADMIN",
        name: "Phần mềm, kế toán, pháp lý",
        name_en: "Software, admin, legal",
        kind: "EXPENSE",
        target_percent: Some(500),
        warning_percent: Some(700),
        sort_order: 510,
    },
    DefaultAccountingCategory {
        code: "TRAINING_QA",
        name: "Đào tạo, kiểm soát chất lượng",
        name_en: "Training and quality",
        kind: "EXPENSE",
        target_percent: Some(200),
        warning_percent: Some(300),
        sort_order: 610,
    },
    DefaultAccountingCategory {
        code: "RESERVE",
        name: "Dự phòng hoàn tiền, bảo hành",
        name_en: "Refund and warranty reserve",
        kind: "EXPENSE",
        target_percent: Some(200),
        warning_percent: Some(400),
        sort_order: 710,
    },
    DefaultAccountingCategory {
        code: "OTHER_EXPENSE",
        name: "Chi phí khác",
        name_en: "Other expense",
        kind: "EXPENSE",
        target_percent: Some(200),
        warning_percent: Some(500),
        sort_order: 900,
    },
];

/// Adds the default categories a clinic does not have yet.
pub(crate) async fn ensure_accounting_categories(
    tx: &Transaction<'_>,
    org_id: &str,
    now: PrimitiveDateTime,
) -> ApiResult<()> {
    for cat in DEFAULT_ACCOUNTING_CATEGORIES {
        let id = generate_id("acat_")?;
        tx.execute(
            r#"INSERT INTO "AccountingCategory" (
                   "id", "organizationId", "code", "name", "nameEn", "kind",
                   "targetPercent", "warningPercent", "sortOrder", "active", "createdAt", "updatedAt"
               )
               VALUES (
                   $1, $2, $3, $4, $5, $6,
                   $7::bigint / 100.0, $8::bigint / 100.0, $9, true, $10, $10
               )
               ON CONFLICT ("organizationId", "code") DO NOTHING"#,
            &[
                &id,
                &org_id,
                &cat.code,
                &cat.name,
                &cat.name_en,
                &cat.kind,
                &cat.target_percent,
                &cat.warning_percent,
                &cat.sort_order,
                &now,
            ],
        )
        .await?;
    }
    Ok(())
}
