use super::{ARCHES, Failure, LABELS, Markup, Result, Value, html, json};
use crate::language::text as t;

const AREAS: [(&str, &str); 8] = [
    ("M", "Mặt gần"),
    ("D", "Mặt xa"),
    ("B", "Mặt ngoài"),
    ("L", "Mặt trong"),
    ("O", "Mặt nhai"),
    ("I", "Rìa cắn"),
    ("crown", "Thân răng"),
    ("root", "Chân răng"),
];
const FINDINGS: [(&str, &str, &str, &str, &str); 5] = [
    ("caries", "Sâu răng", "caries", "condition", "observed"),
    (
        "existing",
        "Đã phục hồi",
        "restoration",
        "restoration",
        "existing",
    ),
    (
        "inlayOnlay",
        "Inlay / Onlay",
        "inlay-onlay",
        "restoration",
        "existing",
    ),
    (
        "planned",
        "Dự kiến điều trị",
        "treatment",
        "procedure",
        "planned",
    ),
    ("watch", "Theo dõi", "watch", "condition", "monitoring"),
];

fn tooth_select(key: &str, label: &str) -> Markup {
    html! {label{(t(label)) select name=(key) required{
    option value=""{(t("Chọn răng"))}
    @for (i,arch) in ARCHES.iter().enumerate(){
    optgroup label=(t(["Vĩnh viễn trên","Vĩnh viễn dưới","Răng sữa trên","Răng sữa dưới"][i])){
    @for tooth in *arch{option value=(tooth){"R" (tooth)}}
    }}
    }}}
}
pub(super) fn form(patient: &str, stage: &str, revision: i32) -> Markup {
    html! {
    @for (op,title) in [("area","Mặt răng, thân và chân răng"),("bridge","Cầu răng")]{
    details.note{summary{(t(title))}
    form.stack method="post" action="/clinical/chart"{
    input type="hidden" name="patient" value=(patient);
    input type="hidden" name="stage" value=(stage);
    input type="hidden" name="revision" value=(revision);
    input type="hidden" name="marker" value=(op);
    @if op=="area"{
    (tooth_select("tooth","Răng"))
    label{(t("Vị trí")) select name="area" required{option value=""{(t("Chọn vị trí"))}
    @for (key,label) in AREAS{option value=(key){(t(label))}}}}
    small{(t("Chọn rìa cắn cho răng trước, mặt nhai cho răng sau."))}
    label{(t("Tình trạng")) select name="finding" required{option value=""{(t("Chọn tình trạng"))}
    @for (key,label,..) in FINDINGS{option value=(key){(t(label))}}}}
    small{(t("Lưu sẽ thay tình trạng trước đó tại vị trí đã chọn."))}
    }@else{
    (tooth_select("tooth","Răng đầu"))
    (tooth_select("end","Răng cuối"))
    small{(t("Cầu răng gồm tất cả răng liên tiếp giữa hai đầu trên cùng một cung hàm."))}
    }
    button{(t("Lưu ghi nhận"))}
    details{summary{(t("Gỡ ghi nhận"))}small{(t("Chọn chính xác nội dung hiện có rồi xác nhận gỡ."))}button name="remove" value="yes"{(t("Xác nhận gỡ ghi nhận"))}}
    }}
    }}
}

pub(super) fn surface_map(n: u8, marks: &[&Value]) -> Markup {
    let upper = matches!(n / 10, 1 | 2 | 5 | 6);
    let right = matches!(n / 10, 1 | 4 | 5 | 8);
    let sides = [
        (if upper { "B" } else { "L" }, "M10 10H90L68 32H32Z"),
        (if right { "M" } else { "D" }, "M90 10V90L68 68V32Z"),
        (if upper { "L" } else { "B" }, "M90 90H10L32 68H68Z"),
        (if right { "D" } else { "M" }, "M10 90V10L32 32V68Z"),
        (if n % 10 <= 3 { "I" } else { "O" }, "M32 32H68V68H32Z"),
    ];
    html! {
        svg.surface-map viewBox="0 0 100 100"{
            @for (side,path) in sides{
                @let label=AREAS.iter().find(|x|x.0==side).map_or(side,|x|t(x.1));
                @let condition=marks.iter().find(|e|e["target"]["surface"]==side).and_then(|e|e["attributes"]["conditionId"].as_str()).unwrap_or("");
                path d=(path) data-side=(side) data-condition=(condition) role="button" tabindex="0" aria-label={"R" (n) " · " (label)}{title{(label)}}
            }
        }
    }
}

pub(super) fn description(e: &Value) -> String {
    if e["conceptId"] == "bridge" {
        return t("Cầu răng").into();
    }
    if let Some((_, label)) = LABELS.iter().find(|m| e["attributes"]["markerId"] == m.0) {
        return t(label).to_string();
    }
    let concept = e["conceptId"].as_str().unwrap_or_default();
    let label = FINDINGS
        .iter()
        .find(|m| e["attributes"]["conditionId"] == m.0)
        .map_or(concept, |m| t(m.1));
    if let Some((_, part)) = AREAS
        .iter()
        .find(|x| e["target"]["region"] == x.0 || e["target"]["surface"] == x.0)
    {
        format!("{} · {label}", t(part))
    } else {
        label.to_owned()
    }
}

fn dentition(n: u8) -> &'static str {
    if n >= 50 { "primary" } else { "adult" }
}

pub(super) fn finding(n: u8, area: &str, condition: &str) -> Result<Value> {
    let (_, _, concept, kind, status) = FINDINGS
        .iter()
        .find(|x| x.0 == condition)
        .ok_or(Failure::Invalid)?;
    if !AREAS.iter().any(|x| x.0 == area)
        || (area == "I" && n % 10 > 3)
        || (area == "O" && n % 10 <= 3)
    {
        return Err(Failure::Invalid);
    }
    let (scope, id) = if matches!(area, "crown" | "root") {
        ("region", format!("region:{n}:{area}:condition"))
    } else {
        ("surface", format!("surface:{n}:{area}"))
    };
    let mut target = json!({"scope":scope,"teeth":[n.to_string()],"dentition":dentition(n)});
    target[scope] = json!(area);
    Ok(
        json!({"id":id,"conceptId":concept,"kind":kind,"status":status,"target":target,"attributes":{"conditionId":condition}}),
    )
}

pub(super) fn bridge(start: u8, end: u8) -> Result<Value> {
    let arch = ARCHES
        .iter()
        .find(|a| a.contains(&start) && a.contains(&end) && start != end)
        .ok_or(Failure::Invalid)?;
    let pos = |n| arch.iter().position(|t| *t == n).ok_or(Failure::Invalid);
    let (a, b) = (pos(start)?, pos(end)?);
    let teeth: Vec<_> = arch[a.min(b)..=a.max(b)]
        .iter()
        .map(u8::to_string)
        .collect();
    let kind = dentition(start);
    Ok(
        json!({"id":format!("bridge:{kind}:{}",teeth.join("-")),"conceptId":"bridge","kind":"prosthesis","status":"existing","target":{"scope":"span","teeth":teeth,"dentition":kind}}),
    )
}
