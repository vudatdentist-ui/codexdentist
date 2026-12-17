use crate::language::text as t;
use crate::{Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html};
use serde_json::{Value, json};
use tokio_postgres::Client;
mod area;
mod decode;
mod history;
pub use history::history;
mod assessment;

const ARCHES: [&[u8]; 4] = [
    &[
        18, 17, 16, 15, 14, 13, 12, 11, 21, 22, 23, 24, 25, 26, 27, 28,
    ],
    &[
        48, 47, 46, 45, 44, 43, 42, 41, 31, 32, 33, 34, 35, 36, 37, 38,
    ],
    &[55, 54, 53, 52, 51, 61, 62, 63, 64, 65],
    &[85, 84, 83, 82, 81, 71, 72, 73, 74, 75],
];
const LABELS: [(&str, &str); 11] = [
    ("caries", "Sâu răng"),
    ("pulpitis", "Viêm tủy"),
    ("periodontitis", "Viêm nha chu"),
    ("boneLoss", "Tiêu xương"),
    ("periapical", "Tổn thương quanh chóp"),
    ("implant", "Implant"),
    ("rootCanal", "Điều trị tủy"),
    ("crown", "Mão răng"),
    ("missing", "Mất răng"),
    ("extraction", "Dự kiến nhổ"),
    ("fracture", "Nứt vỡ"),
];
const STAGES: [(&str, &str); 3] = [
    ("INITIAL", "Ban đầu"),
    ("CURRENT", "Hiện tại"),
    ("EXPECTED", "Dự kiến"),
];
const READ: &str = r#"SELECT id,"initialRevision","initialSnapshot"::text,"currentRevision","currentSnapshot"::text,"expectedRevision","expectedSnapshot"::text
    FROM "PatientOdontogram" WHERE "patientId"=$1 AND "organizationId"=$2 AND "clinicId"=$3"#;

fn blank() -> Value {
    json!({"version":2,"entries":[],"generalAssessment":{"both":{},"upper":{},"lower":{},"notes":{"both":"","upper":"","lower":""}}})
}

fn snapshot(row: Option<&tokio_postgres::Row>, index: usize) -> Result<(i32, Value)> {
    let rev = row.map_or(0, |r| r.get(1 + index * 2));
    let data = match row.and_then(|r| r.get::<_, Option<&str>>(2 + index * 2)) {
        Some(text) => decode::read(text)?,
        None => blank(),
    };
    Ok((rev, data))
}

fn difference(before: &Value, after: &Value, stage: &str) -> Markup {
    use std::collections::{BTreeMap, BTreeSet};
    fn index(data: &Value) -> Option<BTreeMap<&str, &Value>> {
        let mut map = BTreeMap::new();
        for entry in data["entries"].as_array()? {
            let teeth = entry["target"]["teeth"].as_array()?;
            if teeth.is_empty()
                || teeth.iter().any(|n| n.as_str().is_none())
                || map.insert(entry["id"].as_str()?, entry).is_some()
            {
                return None;
            }
        }
        Some(map)
    }
    let (Some(old), Some(new)) = (index(before), index(after)) else {
        return html! {};
    };
    let mut changed = BTreeSet::new();
    for (source, other) in [(&old, &new), (&new, &old)] {
        for (id, entry) in source {
            if other.get(id) != Some(entry) {
                for tooth in entry["target"]["teeth"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    changed.insert(format!("R{tooth}"));
                }
            }
        }
    }
    let assessment = before["generalAssessment"] != after["generalAssessment"];
    html! {aside.note{
        strong{(t("So với mốc "))(t(stage))}
        @if !changed.is_empty(){
            p{(t("Răng thay đổi")) " · " (changed.into_iter().collect::<Vec<_>>().join(", "))}
        }@else if !assessment{
            p{(t("Không thay đổi so với mốc trước"))}
        }
        @if assessment{p{(t("Đã thay đổi đánh giá tổng quát"))}}
    }}
}

#[test]
fn compares_all_targets_without_depending_on_entry_order() {
    let crown = entry(11, "crown");
    let bridge = area::bridge(54, 52).unwrap();
    let before = json!({"entries":[crown,bridge]});
    let reordered = json!({"entries":[bridge,crown]});
    assert!(
        difference(&before, &reordered, "Ban đầu")
            .into_string()
            .contains("Không thay đổi so với mốc trước")
    );
    let removed = json!({"entries":[crown]});
    assert!(
        difference(&before, &removed, "Ban đầu")
            .into_string()
            .contains("Răng thay đổi · R52, R53, R54")
    );
    let mut changed = before.clone();
    changed["entries"][0]["status"] = json!("planned");
    assert!(
        difference(&before, &changed, "Ban đầu")
            .into_string()
            .contains("Răng thay đổi · R11")
    );
    let invalid = json!({"entries":[crown,crown]});
    assert!(
        difference(&invalid, &removed, "Ban đầu")
            .into_string()
            .is_empty()
    );
}

fn findings(entries: &[Value]) -> Markup {
    html! {
    @for entry in entries{
        @let label=area::description(entry);
        @if let Some(teeth)=entry["target"]["teeth"].as_array(){
            p{@for tooth in teeth{"R" (tooth.as_str().unwrap_or("")) " · "}(label)}
        }
    }
    }
}

pub async fn panel(db: &Client, a: &auth::Actor, patient: &str, selected: &str) -> Result<Markup> {
    if !a.clinical() {
        return Ok(html! {});
    }
    let row = db.query_opt(READ, &[&patient, &a.org, &a.clinic]).await?;
    let stages = [
        snapshot(row.as_ref(), 0)?,
        snapshot(row.as_ref(), 1)?,
        snapshot(row.as_ref(), 2)?,
    ];
    let chosen = STAGES.iter().find(|s| s.0 == selected).map(|s| s.0);
    Ok(html! {details.note open{
        summary{(t("Sơ đồ răng"))}
        div.chart-stages hidden{
            @for (i,(stage,label)) in [("INITIAL","Hiện trạng ban đầu"),("CURRENT","Tình trạng hiện tại"),("EXPECTED","Kết quả kỳ vọng")].iter().enumerate(){
                button type="button" data-view=(stage) aria-controls={"chart-" (stage)} disabled[i>0 && row.is_none()]{b{(i+1)}(t(label))}
            }
        }
        @for (i,(stage,title)) in STAGES.iter().enumerate(){
            @if i==0||row.is_some(){
                @let (rev,ref data)=stages[i];
                details.note id={"chart-" (stage)} open[*stage==chosen.unwrap_or("INITIAL") || row.is_none()]{
                    summary{(t(title)) " · " @if rev==0{(t("Chưa ghi nhận"))}@else{(t("Phiên bản ")) (rev)}}
                    @if rev>0{
                        a href=(format!("/clinical/chart/history?patient={patient}&stage={stage}")){(t("Lịch sử sơ đồ răng")) " · " (t(title))}
                    }
                    @if data["version"]==2 && let Some(entries)=data["entries"].as_array(){
                        @if i>0 && rev>0 {
                            @let (previous,ref before)=stages[i-1];
                            @if previous>0 && before["version"]==2 {
                                (difference(before,data,STAGES[i-1].1))
                            }
                        }
                        (findings(entries))
                        form.stack method="post" action="/clinical/chart"{
                            input type="hidden" name="patient" value=(patient);
                            input type="hidden" name="stage" value=(stage);
                            input type="hidden" name="revision" value=(rev);
                            div.chart-tools{
                            div.dentition hidden{
                                button type="button" data-set="adult" aria-pressed="true"{(t("Răng vĩnh viễn"))}
                                button type="button" data-set="primary" aria-pressed="false"{(t("Răng sữa"))}
                            }
                            small.chart-hint hidden{(t("Chọn răng để thêm dịch vụ. Để ghi nhận dấu hiệu, chọn dấu hiệu trước rồi chọn một răng."))}
                            label{(t("Dấu hiệu hoặc can thiệp")) select name="marker" required{
                                option value=""{(t("Chọn ghi nhận"))}
                                @for (key,label) in LABELS{option value=(key){(t(label))}}
                            }}
                            }
                            div.chart-scroll{
                            @for (set,pair) in ARCHES.as_chunks::<2>().0.iter().enumerate(){
                              div.jaws.primary[set==1]{
                                div.orientation{span{(t("Phải bệnh nhân"))}strong{(t("Đường giữa"))}span{(t("Trái bệnh nhân"))}}
                                @for (arch,teeth) in pair.iter().enumerate(){
                                @if arch==1{div.bite{(t("Mặt phẳng cắn"))}}
                                small{(t(if arch==0{"Hàm trên"}else{"Hàm dưới"}))}
                                div.arch.lower-row[arch==1]{
                                    @for tooth in *teeth{
                                        @let number=tooth.to_string();
                                        @let marks=entries.iter().filter(|e|e["target"]["teeth"].as_array().is_some_and(|arr|arr.iter().any(|t|t==&number))).collect::<Vec<_>>();
                                        @let marker=marks.iter().rev().find_map(|m|m["attributes"]["markerId"].as_str()).unwrap_or("");
                                        @let desc=marks.iter().map(|m|area::description(m)).collect::<Vec<_>>().join(" · ");
                                        div.tooth-cell data-fdi=(tooth){
                                        label class=(if !marks.is_empty(){"marked"}else{""}) title=(format!("R{number} {desc}")){
                                            input type="radio" name="tooth" value=(tooth) required aria-label=(format!("{} {number} {desc}",t("Răng")));
                                            span{img class=(if arch%2==1{"lower"}else{"upper"}) src=(crate::teeth::illustration(*tooth,marker)) alt="";b{(tooth)}}
                                        }
                                        (area::surface_map(*tooth,&marks))
                                        }
                                    }
                                }
                                }
                              }
                            }
                            }
                            small.marker-hint{(t("Ô xanh đã có ghi nhận. Chọn răng rồi lưu để thêm dấu hiệu."))}
                            button.save-marker{(t("Thêm ghi nhận"))}
                            @if !entries.is_empty(){details{
                                summary{(t("Gỡ dấu hiệu đã chọn"))}
                                small{(t("Phiên bản trước vẫn được lưu. Chỉ dấu hiệu đã chọn trên răng này sẽ được gỡ."))}
                                button name="remove" value="yes"{(t("Xác nhận gỡ"))}
                            }}
                        }
                        @if rev>0 && *data!=blank(){
                            details.note{
                                summary{(t("Đặt lại riêng mốc ")) (t(title))}
                                form.stack method="post" action="/clinical/chart"{
                                    input type="hidden" name="patient" value=(patient);
                                    input type="hidden" name="stage" value=(stage);
                                    input type="hidden" name="revision" value=(rev);
                                    input type="hidden" name="clear" value=(stage);
                                    label.confirm{input type="checkbox" name="confirm" value="yes" required;
                                        (t("Tạo phiên bản trống cho mốc này. Giữ nguyên hai mốc khác và lịch sử."))}
                                    button{(t("Đặt lại mốc này"))}
                                }
                            }
                        }
                        (area::form(patient,stage,rev))
                        (assessment::form(patient,stage,rev,&data["generalAssessment"]))
                        @if i>0 && let Some(r)=&row{
                            @let from=r.get::<_,i32>(1+(i-1)*2);
                            @if from>0{details.note{
                                summary{(t("Sao chép từ mốc ")) (t(STAGES[i-1].1))}
                                form.stack method="post" action="/clinical/chart"{
                                    input type="hidden" name="patient" value=(patient);
                                    input type="hidden" name="stage" value=(stage);
                                    input type="hidden" name="revision" value=(rev);
                                    input type="hidden" name="copy" value=(from);
                                    label.confirm{input type="checkbox" name="confirm" value="yes" required;
                                        (t("Thay nội dung mốc ")) (t(title)) (t(" bằng phiên bản ")) (from) (t(" của mốc ")) (t(STAGES[i-1].1))}
                                    button{(t("Xác nhận sao chép"))}
                                }
                            }}
                        }
                    }@else{p{(t("Định dạng sơ đồ cũ. Cần chuyển đổi trước khi cập nhật."))}}
                }
            }
        }
        @if let Some(r)=row && stages.iter().all(|(_,v)|v["version"]==2 && v["entries"].is_array()){
            details.note{summary{(t("Đặt lại cả ba mốc"))}
                form.stack method="post" action="/clinical/chart"{
                    input type="hidden" name="patient" value=(patient);
                    input type="hidden" name="stage" value="ALL";
                    @for (field,n) in [("revision",1),("current",3),("expected",5)]{
                        input type="hidden" name=(field) value=(r.get::<_,i32>(n));
                    }
                    label.confirm{input type="checkbox" name="confirm" value="yes" required;
                        (t("Tạo phiên bản trống cho cả ba mốc. Các phiên bản trước vẫn được lưu."))}
                    button{(t("Xác nhận đặt lại sơ đồ"))}
                }
            }
        }
    }})
}

#[derive(serde::Deserialize)]
pub struct Edit {
    patient: String,
    stage: String,
    revision: i32,
    #[serde(default)]
    tooth: u8,
    #[serde(default)]
    marker: String,
    area: Option<String>,
    finding: Option<String>,
    end: Option<u8>,
    scope: Option<String>,
    #[serde(flatten)]
    fields: std::collections::HashMap<String, String>,
    copy: Option<i32>,
    clear: Option<String>,
    current: Option<i32>,
    expected: Option<i32>,
    confirm: Option<String>,
    remove: Option<String>,
}

fn entry(number: u8, marker: &str) -> Value {
    let tooth = number.to_string();
    let mut target =
        json!({"teeth":[tooth],"scope":"tooth","dentition":if number>=50{"primary"}else{"adult"}});
    let region = match marker {
        "caries" | "crown" | "fracture" => Some("crown"),
        "rootCanal" | "periapical" => Some("root"),
        _ => None,
    };
    if let Some(r) = region {
        target["scope"] = json!("region");
        target["region"] = json!(r);
    }
    let (kind, status) = match marker {
        "implant" | "crown" => ("prosthesis", "existing"),
        "rootCanal" => ("procedure", "existing"),
        "extraction" => ("procedure", "planned"),
        _ => ("condition", "observed"),
    };
    json!({"id":format!("marker:{tooth}:{marker}"),"conceptId":format!("marker.{marker}"),"kind":kind,"status":status,"target":target,"attributes":{"markerId":marker}})
}

pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Edit>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.clinical() {
        return Err(Failure::Forbidden);
    }
    let reset = f.stage == "ALL";
    let index = if reset {
        0
    } else {
        STAGES
            .iter()
            .position(|(s, _)| *s == f.stage)
            .ok_or(Failure::Invalid)?
    };
    let single = f.clear.is_some();
    if (single
        && (reset || f.clear.as_ref() != Some(&f.stage) || f.copy.is_some() || f.scope.is_some()))
        || (!reset && (f.current.is_some() || f.expected.is_some()))
    {
        return Err(Failure::Invalid);
    }
    let editing = !reset && !single && f.copy.is_none() && f.scope.is_none();
    if (f.scope.is_some() && (reset || f.copy.is_some()))
        || (f.scope.is_none() && !f.fields.is_empty())
    {
        return Err(Failure::Invalid);
    }
    if (editing
        && (!ARCHES.iter().any(|a| a.contains(&f.tooth))
            || !(matches!(f.marker.as_str(), "area" | "bridge")
                || LABELS.iter().any(|(k, _)| *k == f.marker))))
        || ((f.area.is_some() || f.finding.is_some()) && f.marker != "area")
        || (f.end.is_some() && f.marker != "bridge")
        || (!editing
            && (f.confirm.as_deref() != Some("yes")
                || f.remove.is_some()
                || f.tooth != 0
                || !f.marker.is_empty()))
        || (index == 0 && f.copy.is_some())
        || f.patient.is_empty()
        || !f
            .patient
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    tx.query_opt(r#"SELECT id FROM "Patient" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 FOR UPDATE"#,&[&f.patient,&a.org,&a.clinic]).await?.ok_or(Failure::Forbidden)?;
    let row = tx.query_opt(READ, &[&f.patient, &a.org, &a.clinic]).await?;
    let (revision, mut data) = snapshot(row.as_ref(), index)?;
    if revision != f.revision
        || data["version"] != 2
        || !data["entries"].is_array()
        || (row.is_none() && index != 0)
    {
        return Err(Failure::Stale);
    }
    if reset {
        let r = row.as_ref().ok_or(Failure::Stale)?;
        for i in 0..3 {
            let (_, stage) = snapshot(Some(r), i)?;
            if stage["version"] != 2 || !stage["entries"].is_array() {
                return Err(Failure::Stale);
            }
        }
        let before = [revision, r.get(3), r.get(5)];
        if Some(before[1]) != f.current || Some(before[2]) != f.expected {
            return Err(Failure::Stale);
        }
        let id: &str = r.get(0);
        let blank = blank().to_string();
        if tx.execute(r#"UPDATE "PatientOdontogram" SET "initialSnapshot"=$2::text::jsonb,"currentSnapshot"=$2::text::jsonb,"expectedSnapshot"=$2::text::jsonb,
         "initialRevision"="initialRevision"+1,"currentRevision"="currentRevision"+1,"expectedRevision"="expectedRevision"+1,
         "initialUpdatedAt"=now(),"currentUpdatedAt"=now(),"expectedUpdatedAt"=now(),"updatedAt"=now(),"updatedById"=$3
         WHERE id=$1 AND "initialRevision"=$4 AND "currentRevision"=$5 AND "expectedRevision"=$6"#,
         &[&id,&blank,&a.user,&before[0],&before[1],&before[2]]).await?!=1{return Err(Failure::Stale)}
        for ((stage, _), prev) in STAGES.into_iter().zip(before) {
            record(&tx, &a, &f.patient, id, stage, prev + 1, &blank).await?;
        }
        tx.commit().await?;
        return Ok(back(&f.patient, "INITIAL"));
    }
    if single {
        let empty = blank();
        if revision <= 0 || data == empty {
            return Err(Failure::Stale);
        }
        data = empty;
    } else if let Some(source) = f.copy {
        let (from, original) = snapshot(row.as_ref(), index - 1)?;
        if from != source
            || from <= 0
            || original["version"] != 2
            || !original["entries"].is_array()
        {
            return Err(Failure::Stale);
        }
        data = original;
    } else if let Some(scope) = f.scope.as_deref() {
        assessment::update(&mut data["generalAssessment"], scope, f.fields)?;
    } else {
        let entries = data["entries"].as_array_mut().ok_or(Failure::Invalid)?;
        let new = match f.marker.as_str() {
            "area" => area::finding(
                f.tooth,
                f.area.as_deref().ok_or(Failure::Invalid)?,
                f.finding.as_deref().ok_or(Failure::Invalid)?,
            )?,
            "bridge" => area::bridge(f.tooth, f.end.ok_or(Failure::Invalid)?)?,
            _ => entry(f.tooth, &f.marker),
        };
        if f.remove.as_deref() == Some("yes") {
            let pos = entries
                .iter()
                .position(|e| e == &new)
                .ok_or(Failure::Invalid)?;
            entries.remove(pos);
        } else if f.marker == "area"
            && let Some(prev) = entries.iter_mut().find(|e| e["id"] == new["id"])
        {
            if f.remove.is_some() || prev["target"] != new["target"] || *prev == new {
                return Err(Failure::Invalid);
            }
            for key in ["conceptId", "kind", "status"] {
                prev[key] = new[key].clone();
            }
            if !prev["attributes"].is_object() {
                return Err(Failure::Invalid);
            }
            prev["attributes"]["conditionId"] = new["attributes"]["conditionId"].clone();
        } else {
            if f.remove.is_some()
                || entries.len() >= 900
                || entries.iter().any(|e| e["id"] == new["id"])
            {
                return Err(Failure::Invalid);
            }
            entries.push(new);
        }
    }
    let text = data.to_string();
    if text.len() > 65536 {
        return Err(Failure::Invalid);
    }
    let next = revision.checked_add(1).ok_or(Failure::Invalid)?;
    let mut stages = vec![f.stage.as_str()];
    let id = if let Some(row) = row {
        let id = row.get::<_, String>(0);
        let sql = match f.stage.as_str() {
            "INITIAL" => {
                r#"UPDATE "PatientOdontogram" SET "initialSnapshot"=$2::text::jsonb,"initialRevision"=$3,"initialUpdatedAt"=now(),"updatedAt"=now(),"updatedById"=$4 WHERE id=$1 AND "initialRevision"=$5"#
            }
            "CURRENT" => {
                r#"UPDATE "PatientOdontogram" SET "currentSnapshot"=$2::text::jsonb,"currentRevision"=$3,"currentUpdatedAt"=now(),"updatedAt"=now(),"updatedById"=$4 WHERE id=$1 AND "currentRevision"=$5"#
            }
            "EXPECTED" => {
                r#"UPDATE "PatientOdontogram" SET "expectedSnapshot"=$2::text::jsonb,"expectedRevision"=$3,"expectedUpdatedAt"=now(),"updatedAt"=now(),"updatedById"=$4 WHERE id=$1 AND "expectedRevision"=$5"#
            }
            _ => return Err(Failure::Invalid),
        };
        if tx
            .execute(sql, &[&id, &text, &next, &a.user, &revision])
            .await?
            != 1
        {
            return Err(Failure::Stale);
        }
        id
    } else {
        let id = auth::id()?;
        tx.execute(r#"INSERT INTO "PatientOdontogram"(id,"organizationId","clinicId","patientId","initialSnapshot","currentSnapshot","updatedById","updatedAt")
        VALUES($1,$2,$3,$4,$5::text::jsonb,$5::text::jsonb,$6,now())"#,&[&id,&a.org,&a.clinic,&f.patient,&text,&a.user]).await?;
        stages.push("CURRENT");
        id
    };
    for stage in stages {
        record(&tx, &a, &f.patient, &id, stage, next, &text).await?;
    }
    tx.commit().await?;
    Ok(back(&f.patient, &f.stage))
}

fn back(patient: &str, stage: &str) -> Redirect {
    Redirect::to(&format!(
        "/journey?patient={patient}&chart={stage}#chart-{stage}"
    ))
}

async fn record(
    tx: &tokio_postgres::Transaction<'_>,
    a: &auth::Actor,
    patient: &str,
    id: &str,
    stage: &str,
    next: i32,
    text: &str,
) -> Result<()> {
    tx.execute(r#"INSERT INTO "PatientOdontogramRevision"(id,"organizationId","clinicId","patientId","odontogramId",stage,revision,snapshot,"createdById")
        VALUES($1,$2,$3,$4,$5,$6::text::"OdontogramStage",$7,$8::text::jsonb,$9)"#,&[&auth::id()?,&a.org,&a.clinic,&patient,&id,&stage,&next,&text,&a.user]).await?;
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
    VALUES($1,$2,$3,'patient.odontogram.updated','PatientOdontogram',$4,jsonb_build_object('stage',$5::text,'revision',$6::int))"#,&[&auth::id()?,&a.org,&a.user,&id,&stage,&next]).await?;
    Ok(())
}
