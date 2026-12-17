use super::{
    Failure, HeaderMap, Markup, Pool, Result, STAGES, State, Value, assessment, auth, findings,
    html, t,
};
use crate::views;
use axum::extract::Query;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Filter {
    patient: String,
    stage: String,
    #[serde(default)]
    page: u32,
}

pub async fn history(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Query(f): Query<Filter>,
) -> Result<Markup> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.clinical() {
        return Err(Failure::Forbidden);
    }
    let (stage, title) = STAGES
        .into_iter()
        .find(|s| s.0 == f.stage)
        .ok_or(Failure::Invalid)?;
    let patient = &f.patient;
    if f.page > 20000
        || patient.is_empty()
        || !patient
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(Failure::Invalid);
    }
    let chart=db.query_opt(r#"SELECT o.id,p."fullName" FROM "PatientOdontogram" o
        JOIN "Patient" p ON p.id=o."patientId" AND p."organizationId"=o."organizationId" AND p."clinicId"=o."clinicId"
        WHERE o."organizationId"=$1 AND o."clinicId"=$2 AND o."patientId"=$3"#,
        &[&a.org,&a.clinic,patient]).await?.ok_or(Failure::Forbidden)?;
    let rows=db.query(r#"SELECT r.revision,to_char(r."createdAt"+interval '7 hours','DD/MM/YYYY HH24:MI'),u."fullName",r.snapshot::text
        FROM "PatientOdontogramRevision" r LEFT JOIN "User" u ON u.id=r."createdById" AND u."organizationId"=r."organizationId"
        WHERE r."organizationId"=$1 AND r."clinicId"=$2 AND r."patientId"=$3 AND r."odontogramId"=$4
        AND r.stage=$5::text::"OdontogramStage" ORDER BY r.revision DESC LIMIT 6 OFFSET $6"#,
        &[&a.org,&a.clinic,patient,&chart.get::<_,&str>(0),&stage,&(5*i64::from(f.page))]).await?;
    let link =
        |page: u32| format!("/clinical/chart/history?patient={patient}&stage={stage}&page={page}");
    Ok(views::workspace(
        &a,
        "Lịch sử sơ đồ răng",
        html! {
            section.panel.stack{
                h2{(chart.get::<_,&str>(1)) " · " (t(title))}
                a href=(format!("/journey?patient={patient}&chart={stage}#chart-{stage}")){(t("Sơ đồ răng"))}
                @if rows.is_empty(){p{(t("Không có phiên bản trên trang này."))}}
                @for (index,r) in rows.iter().take(5).enumerate(){
                    @let data:Value=super::decode::read(r.get(3))?;
                    details.note open[index==0]{
                        summary{(t("Phiên bản ")) (r.get::<_,i32>(0)) " · " (r.get::<_,&str>(1))
                            @if let Some(author)=r.get::<_,Option<&str>>(2){" · " (author)}
                        }
                        @if data["version"]==2 && let Some(entries)=data["entries"].as_array(){
                            @if entries.is_empty(){p{(t("Không có ghi nhận trên răng."))}}
                            (findings(entries))
                            (assessment::summary(&data["generalAssessment"]))
                        }@else{p{(t("Định dạng sơ đồ cũ. Cần chuyển đổi trước khi cập nhật."))}}
                    }
                }
                div.actions{
                    @if f.page>0{a href=(link(f.page-1)){(t("Mới hơn"))}}
                    @if rows.len()>5 && f.page<20000{a href=(link(f.page+1)){(t("Cũ hơn"))}}
                }
            }
        },
    ))
}
