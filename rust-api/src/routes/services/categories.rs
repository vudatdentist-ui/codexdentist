use crate::db::{generate_id, to_utc_primitive};
use crate::error::ApiResult;
use time::OffsetDateTime;

/// Code, Vietnamese name and English name.
const DEFAULT_CATEGORIES: &[(&str, &str, &str)] = &[
    ("GENERAL", "Khám, tư vấn", "Exams and consultation"),
    ("PREVENTIVE", "Cạo vôi, dự phòng", "Cleaning and prevention"),
    ("RESTORATIVE", "Trám, phục hồi", "Fillings and restoration"),
    ("ENDO", "Nội nha", "Endodontics"),
    ("PERIO", "Nha chu", "Periodontics"),
    (
        "SURGERY",
        "Nhổ răng, tiểu phẫu",
        "Extractions and minor surgery",
    ),
    ("PROSTHO", "Phục hình, răng sứ", "Crowns and prosthetics"),
    ("IMPLANT", "Implant", "Implants"),
    ("ORTHO", "Chỉnh nha", "Orthodontics"),
    ("PEDO", "Răng trẻ em", "Children's dentistry"),
    ("COSMETIC", "Tẩy trắng, thẩm mỹ", "Whitening and cosmetic"),
    ("OTHER", "Khác", "Other"),
];

/// A service belongs to a group and no screen creates groups, so a clinic that has none starts
/// with these.
pub(super) async fn add_default_categories(
    db: &deadpool_postgres::Client,
    org_id: &str,
) -> ApiResult<()> {
    let now = to_utc_primitive(OffsetDateTime::now_utc());
    for (order, (code, name, name_en)) in (1_i32..).zip(DEFAULT_CATEGORIES) {
        db.execute(
            r#"INSERT INTO "ServiceCategory"
                ("id", "organizationId", "code", "name", "nameEn", "sortOrder", "active",
                 "createdAt", "updatedAt")
               VALUES ($1, $2, $3, $4, $5, $6, true, $7, $7)
               ON CONFLICT ("organizationId", "code") DO NOTHING"#,
            &[
                &generate_id("scat_")?,
                &org_id,
                code,
                name,
                name_en,
                &(order * 10),
                &now,
            ],
        )
        .await?;
    }
    Ok(())
}
