use super::{Failure, Markup, Result, Value, html};
use crate::language::text as t;
use std::collections::HashMap;

type Options = &'static [(&'static str, &'static str)];
type Criteria = &'static [(&'static str, &'static str, Options)];
const SEVERITY: Options = &[("mild", "Nhẹ"), ("moderate", "Vừa"), ("severe", "Nặng")];
const PRESENT: Options = &[("present", "Có")];
const JAW: Criteria = &[
    ("crowding", "Chen chúc", SEVERITY),
    ("spacing", "Thưa răng", SEVERITY),
    ("narrow", "Hẹp cung hàm", PRESENT),
    ("asymmetry", "Bất đối xứng", PRESENT),
];
const BOTH: Criteria = &[
    (
        "gingiva",
        "Nướu",
        &[
            ("healthy", "Khỏe mạnh"),
            ("localized", "Viêm khu trú"),
            ("generalized", "Viêm toàn thể"),
        ],
    ),
    (
        "calculus",
        "Cao răng",
        &[
            ("none", "Không có"),
            ("light", "Ít"),
            ("moderate", "Vừa"),
            ("heavy", "Nhiều"),
        ],
    ),
    (
        "plaque",
        "Mảng bám",
        &[("low", "Ít"), ("moderate", "Vừa"), ("high", "Nhiều")],
    ),
    (
        "oral-hygiene",
        "Vệ sinh răng miệng",
        &[("good", "Tốt"), ("fair", "Trung bình"), ("poor", "Kém")],
    ),
    (
        "angle",
        "Khớp cắn Angle",
        &[
            ("class-i", "Hạng I"),
            ("class-ii-1", "Hạng II phân loại 1"),
            ("class-ii-2", "Hạng II phân loại 2"),
            ("class-iii", "Hạng III"),
        ],
    ),
    (
        "overjet",
        "Độ cắn chìa",
        &[
            ("normal", "Bình thường"),
            ("increased", "Tăng"),
            ("reverse", "Cắn ngược"),
        ],
    ),
    (
        "overbite",
        "Độ cắn phủ",
        &[
            ("normal", "Bình thường"),
            ("deep", "Cắn sâu"),
            ("open", "Cắn hở"),
        ],
    ),
    ("crossbite", "Cắn chéo", PRESENT),
    ("midline", "Đường giữa", &[("deviated", "Lệch")]),
];
const GROUPS: [(&str, &str, Criteria); 3] = [
    ("both", "Đánh giá chung", BOTH),
    ("upper", "Hàm trên", JAW),
    ("lower", "Hàm dưới", JAW),
];

pub(super) fn valid(data: &Value) -> bool {
    let Some(fields) = data.as_object() else {
        return false;
    };
    fields
        .keys()
        .all(|k| matches!(k.as_str(), "upper" | "lower" | "both" | "notes"))
        && GROUPS.into_iter().all(|(scope, _, criteria)| {
            data[scope].as_object().is_some_and(|group| {
                group.iter().all(|(key, v)| {
                    criteria
                        .iter()
                        .any(|(k, _, opts)| k == key && opts.iter().any(|o| v == o.0))
                })
            }) && data.get("notes").is_none_or(|notes| {
                notes.as_object().is_some_and(|m| m.len() == 3)
                    && notes[scope]
                        .as_str()
                        .is_some_and(|s| s.encode_utf16().count() <= 500)
            })
        })
}

pub(super) fn summary(data: &Value) -> Markup {
    html! {
        @for (scope,label,criteria) in GROUPS{
            @let note=data["notes"][scope].as_str().unwrap_or_default();
            @if !note.is_empty() || data[scope].as_object().is_some_and(|g|!g.is_empty()){
                h3{(t(label))}
                @for &(key,title,options) in criteria{
                    @if let Some(value)=data[scope][key].as_str(){
                        p{(t(title)) " · " (options.iter().find(|o|o.0==value).map_or(value,|v|t(v.1)))}
                    }
                }
                @if !note.is_empty(){p{(note)}}
            }
        }
    }
}

pub(super) fn form(patient: &str, stage: &str, revision: i32, data: &Value) -> Markup {
    html! {
    @for (scope,label,criteria) in GROUPS{
    details.note{
     summary{(t(label)) " · " (data[scope].as_object().map_or(0,|m|m.len())) (t(" ghi nhận"))}
     form.stack method="post" action="/clinical/chart"{
      input type="hidden" name="patient" value=(patient);
      input type="hidden" name="stage" value=(stage);
      input type="hidden" name="revision" value=(revision);
      input type="hidden" name="scope" value=(scope);
      @for &(key,title,options) in criteria{
       label{(t(title)) select name=(key){
         option value=""{(t("Chưa ghi nhận"))}
         @for &(value,text) in options{option value=(value) selected[data[scope][key]==value]{(t(text))}}
       }}
      }
      label{(t("Ghi chú")) textarea maxlength="500" name="note"{(data["notes"][scope].as_str().unwrap_or_default())}}
      button name="confirm" value="yes"{(t("Lưu đánh giá"))}
     }
    }}
    }
}
pub(super) fn update(
    data: &mut Value,
    scope: &str,
    mut fields: HashMap<String, String>,
) -> Result<()> {
    let (_, _, criteria) = GROUPS
        .into_iter()
        .find(|g| g.0 == scope)
        .ok_or(Failure::Invalid)?;
    let note = fields
        .remove("note")
        .ok_or(Failure::Invalid)?
        .replace("\r\n", "\n");
    if note.encode_utf16().count() > 500
        || note.contains('\0')
        || !data[scope].is_object()
        || (!data["notes"].is_null() && !data["notes"].is_object())
    {
        return Err(Failure::Invalid);
    }
    let group = data[scope].as_object_mut().ok_or(Failure::Invalid)?;
    for &(key, _, options) in criteria {
        let v = fields.remove(key).ok_or(Failure::Invalid)?;
        if v.is_empty() {
            group.remove(key);
        } else if options.iter().any(|x| x.0 == v) {
            group.insert(key.to_owned(), Value::String(v));
        } else {
            return Err(Failure::Invalid);
        }
    }
    if !fields.is_empty() {
        return Err(Failure::Invalid);
    }
    if data["notes"].is_null() {
        data["notes"] = serde_json::json!({"both":"","upper":"","lower":""});
    }
    data["notes"][scope] = Value::String(note);
    Ok(())
}
