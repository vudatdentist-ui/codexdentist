use crate::Result;
use tokio_postgres::Transaction;

pub enum Series {
    Form,
    Prescription,
}

impl Series {
    pub async fn next(self, tx: &Transaction<'_>) -> Result<String> {
        // Only enum-selected identifiers enter SQL. PostgreSQL serializes concurrent first allocations.
        let (prefix, table, column) = match self {
            Self::Form => ("FRM", "PatientForm", "formNo"),
            Self::Prescription => ("RX", "Prescription", "prescriptionNo"),
        };
        let sql = format!(
            r#"WITH calendar AS (SELECT extract(year FROM now() AT TIME ZONE 'Asia/Ho_Chi_Minh')::int y)
            INSERT INTO "GlobalDocumentSequence"(type,year,"currentValue")
            SELECT $1,y,coalesce((SELECT max(split_part("{column}",'-',3)::int) FROM "{table}"
              WHERE "{column}" ~ ('^'||$1::text||'-'||y||'-[0-9]+$')
              AND NOT EXISTS(SELECT FROM "GlobalDocumentSequence" WHERE type=$1 AND year=y)),0)+1 FROM calendar
            ON CONFLICT(type,year) DO UPDATE SET "currentValue"="GlobalDocumentSequence"."currentValue"+1
            RETURNING year,"currentValue""#
        );
        let row = tx.query_one(&sql, &[&prefix]).await?;
        let year: i32 = row.get(0);
        let number: i32 = row.get(1);
        Ok(format!("{prefix}-{year}-{number:06}"))
    }
}
