//! What a tooth chart may contain, and the reading of charts saved in the first format.

use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};

const MAX_ODONTOGRAM_SNAPSHOT_BYTES: usize = 64 * 1024;
/// Six sites around a tooth, five readings at each, and what is said of the tooth as a whole.
const MAX_ENTRY_ATTRIBUTES: usize = 36;

const ADULT_UPPER_TEETH: &[&str] = &[
    "18", "17", "16", "15", "14", "13", "12", "11", "21", "22", "23", "24", "25", "26", "27", "28",
];

const ADULT_LOWER_TEETH: &[&str] = &[
    "48", "47", "46", "45", "44", "43", "42", "41", "31", "32", "33", "34", "35", "36", "37", "38",
];

const PRIMARY_UPPER_TEETH: &[&str] = &["55", "54", "53", "52", "51", "61", "62", "63", "64", "65"];

const PRIMARY_LOWER_TEETH: &[&str] = &["85", "84", "83", "82", "81", "71", "72", "73", "74", "75"];

const ARCHES: &[&[&str]] = &[
    ADULT_UPPER_TEETH,
    ADULT_LOWER_TEETH,
    PRIMARY_UPPER_TEETH,
    PRIMARY_LOWER_TEETH,
];

const CONDITION_IDS: &[&str] = &["caries", "existing", "inlayOnlay", "planned", "watch"];

const ENTRY_KINDS: &[&str] = &["condition", "restoration", "procedure", "prosthesis"];

const ENTRY_STATUSES: &[&str] = &["observed", "existing", "planned", "monitoring"];

const MARKER_IDS: &[&str] = &[
    "caries",
    "pulpitis",
    "periodontitis",
    "boneLoss",
    "periapical",
    "implant",
    "rootCanal",
    "crown",
    "missing",
    "extraction",
    "fracture",
];

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum OdontogramAttributeValue {
    String(String),
    Number(serde_json::Number),
    Bool(bool),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OdontogramEntryTarget {
    pub scope: String,
    pub teeth: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dentition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OdontogramEntry {
    pub id: String,
    pub concept_id: String,
    pub kind: String,
    pub status: String,
    pub target: OdontogramEntryTarget,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attributes: Option<BTreeMap<String, OdontogramAttributeValue>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneralAssessmentNotes {
    pub both: String,
    pub upper: String,
    pub lower: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneralAssessmentState {
    pub both: BTreeMap<String, String>,
    pub upper: BTreeMap<String, String>,
    pub lower: BTreeMap<String, String>,
    pub notes: GeneralAssessmentNotes,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OdontogramData {
    pub version: u8,
    pub entries: Vec<OdontogramEntry>,
    pub general_assessment: GeneralAssessmentState,
}

impl OdontogramData {
    /// A chart without findings.
    pub fn empty() -> Self {
        Self {
            version: 2,
            entries: Vec::new(),
            general_assessment: GeneralAssessmentState {
                both: BTreeMap::new(),
                upper: BTreeMap::new(),
                lower: BTreeMap::new(),
                notes: GeneralAssessmentNotes {
                    both: String::new(),
                    upper: String::new(),
                    lower: String::new(),
                },
            },
        }
    }
}

/// The chart as it is stored and shown. Charts of the first version come out as the second;
/// anything the chart cannot hold makes the whole snapshot invalid.
pub fn normalize_odontogram_data(value: &Value) -> Option<OdontogramData> {
    let obj = value.as_object()?;
    let version = obj.get("version")?.as_u64()?;
    if version != 1 && version != 2 {
        return None;
    }

    let serialized = serde_json::to_string(value).ok()?;
    if serialized.len() > MAX_ODONTOGRAM_SNAPSHOT_BYTES {
        return None;
    }

    if version == 1 {
        return migrate_legacy_odontogram(obj);
    }

    let entries = normalize_entries(obj.get("entries")?)?;
    let general_assessment = normalize_general_assessment(obj.get("generalAssessment")?)?;

    Some(OdontogramData {
        version: 2,
        entries,
        general_assessment,
    })
}

fn migrate_legacy_odontogram(obj: &Map<String, Value>) -> Option<OdontogramData> {
    let surface_state = normalize_surface_state(obj.get("surfaceState")?)?;
    let anatomy_state = match obj.get("anatomyState") {
        None => Vec::new(),
        Some(val) => normalize_anatomy_state(val)?,
    };
    let marker_state = normalize_marker_state(obj.get("markerState")?)?;
    let bridges = normalize_bridges(obj.get("bridges")?)?;
    let general_assessment = normalize_general_assessment(obj.get("quickDiagnosis")?)?;

    let mut entries = Vec::with_capacity(
        surface_state.len() + anatomy_state.len() + marker_state.len() + bridges.len(),
    );

    for (tooth, surface, condition) in surface_state {
        let id = format!("surface:{tooth}:{surface}");
        let concept_id = condition_concept(&condition).to_owned();
        let kind = condition_kind(&condition).to_owned();
        let status = condition_status(&condition).to_owned();
        let dentition = dentition_for_tooth(&tooth).to_owned();
        let mut attrs = BTreeMap::new();
        attrs.insert(
            "conditionId".to_owned(),
            OdontogramAttributeValue::String(condition),
        );
        entries.push(OdontogramEntry {
            id,
            concept_id,
            kind,
            status,
            target: OdontogramEntryTarget {
                scope: "surface".to_owned(),
                teeth: vec![tooth],
                surface: Some(surface),
                region: None,
                dentition: Some(dentition),
            },
            attributes: Some(attrs),
        });
    }

    for (tooth, region, condition) in anatomy_state {
        let id = format!("region:{tooth}:{region}:condition");
        let concept_id = condition_concept(&condition).to_owned();
        let kind = condition_kind(&condition).to_owned();
        let status = condition_status(&condition).to_owned();
        let dentition = dentition_for_tooth(&tooth).to_owned();
        let mut attrs = BTreeMap::new();
        attrs.insert(
            "conditionId".to_owned(),
            OdontogramAttributeValue::String(condition),
        );
        entries.push(OdontogramEntry {
            id,
            concept_id,
            kind,
            status,
            target: OdontogramEntryTarget {
                scope: "region".to_owned(),
                teeth: vec![tooth],
                surface: None,
                region: Some(region),
                dentition: Some(dentition),
            },
            attributes: Some(attrs),
        });
    }

    for (tooth, marker) in marker_state {
        let id = format!("marker:{tooth}:{marker}");
        let concept_id = format!("marker.{marker}");
        let kind = marker_kind(&marker).to_owned();
        let status = marker_status(&marker).to_owned();
        let target_kind = default_marker_target(&marker);
        let (scope, region) = if target_kind == "tooth" {
            ("tooth".to_owned(), None)
        } else {
            ("region".to_owned(), Some(target_kind.to_owned()))
        };
        let dentition = dentition_for_tooth(&tooth).to_owned();
        let mut attrs = BTreeMap::new();
        attrs.insert(
            "markerId".to_owned(),
            OdontogramAttributeValue::String(marker),
        );
        entries.push(OdontogramEntry {
            id,
            concept_id,
            kind,
            status,
            target: OdontogramEntryTarget {
                scope,
                teeth: vec![tooth],
                surface: None,
                region,
                dentition: Some(dentition),
            },
            attributes: Some(attrs),
        });
    }

    for (id, dentition, teeth) in bridges {
        entries.push(OdontogramEntry {
            id: format!("bridge:{id}"),
            concept_id: "bridge".to_owned(),
            kind: "prosthesis".to_owned(),
            status: "existing".to_owned(),
            target: OdontogramEntryTarget {
                scope: "span".to_owned(),
                teeth,
                surface: None,
                region: None,
                dentition: Some(dentition),
            },
            attributes: None,
        });
    }

    Some(OdontogramData {
        version: 2,
        entries,
        general_assessment,
    })
}

fn normalize_entries(value: &Value) -> Option<Vec<OdontogramEntry>> {
    let arr = value.as_array()?;
    if arr.len() > 900 {
        return None;
    }

    let mut seen_ids = HashSet::with_capacity(arr.len());
    let mut result = Vec::with_capacity(arr.len());

    for candidate in arr {
        let obj = candidate.as_object()?;
        let id = obj.get("id")?.as_str()?;
        let id_len = id.encode_utf16().count();
        if !(1..=160).contains(&id_len) || !seen_ids.insert(id) {
            return None;
        }

        let concept_id = obj.get("conceptId")?.as_str()?;
        if !is_valid_token(concept_id, 80) {
            return None;
        }

        let kind = obj.get("kind")?.as_str()?;
        if !ENTRY_KINDS.contains(&kind) {
            return None;
        }

        let status = obj.get("status")?.as_str()?;
        if !ENTRY_STATUSES.contains(&status) {
            return None;
        }

        let target = normalize_entry_target(obj.get("target")?)?;
        let attributes = match obj.get("attributes") {
            None => None,
            Some(attr_val) => Some(normalize_entry_attributes(attr_val)?),
        };

        result.push(OdontogramEntry {
            id: id.to_owned(),
            concept_id: concept_id.to_owned(),
            kind: kind.to_owned(),
            status: status.to_owned(),
            target,
            attributes,
        });
    }

    Some(result)
}

fn normalize_entry_target(value: &Value) -> Option<OdontogramEntryTarget> {
    let obj = value.as_object()?;
    let raw_teeth = obj.get("teeth")?.as_array()?;
    let mut teeth = Vec::with_capacity(raw_teeth.len());
    let mut seen_teeth = HashSet::with_capacity(raw_teeth.len());
    for item in raw_teeth {
        let tooth = item.as_str()?;
        if !is_tooth(tooth) || !seen_teeth.insert(tooth) {
            return None;
        }
        teeth.push(tooth.to_owned());
    }

    let scope = obj.get("scope")?.as_str()?;
    if !matches!(scope, "tooth" | "surface" | "region" | "span") {
        return None;
    }
    if scope != "span" && teeth.len() != 1 {
        return None;
    }
    if scope == "span" && teeth.len() < 2 {
        return None;
    }

    let dentition = match obj.get("dentition") {
        None => None,
        Some(val) => {
            let s = val.as_str()?;
            if s != "adult" && s != "primary" {
                return None;
            }
            if teeth.iter().any(|t| dentition_for_tooth(t) != s) {
                return None;
            }
            Some(s.to_owned())
        }
    };

    let surface = if scope == "surface" {
        let first_tooth = teeth.first()?;
        let s = obj.get("surface")?.as_str()?;
        if !is_surface_for_tooth(first_tooth, s) {
            return None;
        }
        Some(s.to_owned())
    } else {
        None
    };

    let region = if scope == "region" {
        let r = obj.get("region")?.as_str()?;
        if r != "crown" && r != "root" {
            return None;
        }
        Some(r.to_owned())
    } else {
        None
    };

    if scope == "span" && !is_contiguous_span(&teeth) {
        return None;
    }

    Some(OdontogramEntryTarget {
        scope: scope.to_owned(),
        teeth,
        surface,
        region,
        dentition,
    })
}

fn normalize_entry_attributes(value: &Value) -> Option<BTreeMap<String, OdontogramAttributeValue>> {
    let obj = value.as_object()?;
    if obj.len() > MAX_ENTRY_ATTRIBUTES {
        return None;
    }

    let mut result = BTreeMap::new();
    for (key, entry) in obj {
        if !is_valid_token(key, 48) {
            return None;
        }
        let attr = match entry {
            Value::String(s) => {
                if s.encode_utf16().count() > 500 {
                    return None;
                }
                OdontogramAttributeValue::String(s.clone())
            }
            Value::Number(n) => {
                if !n.as_f64().is_some_and(f64::is_finite) {
                    return None;
                }
                OdontogramAttributeValue::Number(n.clone())
            }
            Value::Bool(b) => OdontogramAttributeValue::Bool(*b),
            _ => return None,
        };
        result.insert(key.clone(), attr);
    }

    Some(result)
}

fn normalize_surface_state(value: &Value) -> Option<Vec<(String, String, String)>> {
    let obj = value.as_object()?;
    if obj.len() > 260 {
        return None;
    }

    let mut result = Vec::with_capacity(obj.len());
    for (key, cond_val) in obj {
        let mut parts = key.split('.');
        let tooth = parts.next()?;
        let surface = parts.next()?;
        if parts.next().is_some() {
            return None;
        }
        let condition = cond_val.as_str()?;
        if !is_tooth(tooth)
            || !is_surface_for_tooth(tooth, surface)
            || !CONDITION_IDS.contains(&condition)
        {
            return None;
        }
        result.push((tooth.to_owned(), surface.to_owned(), condition.to_owned()));
    }

    Some(result)
}

fn normalize_anatomy_state(value: &Value) -> Option<Vec<(String, String, String)>> {
    let obj = value.as_object()?;
    if obj.len() > 104 {
        return None;
    }

    let mut result = Vec::with_capacity(obj.len());
    for (key, cond_val) in obj {
        let mut parts = key.split('.');
        let tooth = parts.next()?;
        let zone = parts.next()?;
        if parts.next().is_some() {
            return None;
        }
        let condition = cond_val.as_str()?;
        if !is_tooth(tooth)
            || (zone != "crown" && zone != "root")
            || !CONDITION_IDS.contains(&condition)
        {
            return None;
        }
        result.push((tooth.to_owned(), zone.to_owned(), condition.to_owned()));
    }

    Some(result)
}

fn normalize_marker_state(value: &Value) -> Option<Vec<(String, String)>> {
    let obj = value.as_object()?;
    if obj.len() > 520 {
        return None;
    }

    let mut result = Vec::with_capacity(obj.len());
    for (key, enabled_val) in obj {
        let mut parts = key.split('.');
        let tooth = parts.next()?;
        let marker = parts.next()?;
        if parts.next().is_some() {
            return None;
        }
        if !is_tooth(tooth) || !MARKER_IDS.contains(&marker) || enabled_val.as_bool() != Some(true)
        {
            return None;
        }
        result.push((tooth.to_owned(), marker.to_owned()));
    }

    Some(result)
}

fn normalize_bridges(value: &Value) -> Option<Vec<(String, String, Vec<String>)>> {
    let arr = value.as_array()?;
    if arr.len() > 32 {
        return None;
    }

    let mut seen = HashSet::with_capacity(arr.len());
    let mut result = Vec::with_capacity(arr.len());

    for item in arr {
        let obj = item.as_object()?;
        let dentition = obj.get("dentition")?.as_str()?;
        if dentition != "adult" && dentition != "primary" {
            return None;
        }

        let raw_teeth = obj.get("teeth")?.as_array()?;
        if raw_teeth.len() < 2 {
            return None;
        }

        let mut teeth = Vec::with_capacity(raw_teeth.len());
        let mut unique_teeth = HashSet::with_capacity(raw_teeth.len());
        for t_val in raw_teeth {
            let t = t_val.as_str()?;
            if !is_tooth(t) || !unique_teeth.insert(t) {
                return None;
            }
            teeth.push(t);
        }

        let first = *teeth.first()?;
        let arch = find_arch(first)?;
        if dentition_for_tooth(first) != dentition {
            return None;
        }

        let mut indexes = Vec::with_capacity(teeth.len());
        for tooth in &teeth {
            let idx = arch.iter().position(|candidate| candidate == tooth)?;
            indexes.push(idx);
        }
        indexes.sort_unstable();
        for pair in indexes.windows(2) {
            if pair[1] != pair[0] + 1 {
                return None;
            }
        }

        let normalized_teeth: Vec<String> = indexes
            .into_iter()
            .filter_map(|idx| arch.get(idx).map(|s| (*s).to_owned()))
            .collect();
        if normalized_teeth.len() != teeth.len() {
            return None;
        }

        let id = format!("{dentition}:{}", normalized_teeth.join("-"));
        if !seen.insert(id.clone()) {
            return None;
        }

        result.push((id, dentition.to_owned(), normalized_teeth));
    }

    Some(result)
}

fn normalize_general_assessment(value: &Value) -> Option<GeneralAssessmentState> {
    let obj = value.as_object()?;

    let both = normalize_assessment_scope("both", obj.get("both")?)?;
    let upper = normalize_assessment_scope("upper", obj.get("upper")?)?;
    let lower = normalize_assessment_scope("lower", obj.get("lower")?)?;

    let mut notes = GeneralAssessmentNotes {
        both: String::new(),
        upper: String::new(),
        lower: String::new(),
    };

    if let Some(notes_val) = obj.get("notes") {
        let notes_obj = notes_val.as_object()?;
        notes.both = validate_assessment_note(notes_obj.get("both")?)?;
        notes.upper = validate_assessment_note(notes_obj.get("upper")?)?;
        notes.lower = validate_assessment_note(notes_obj.get("lower")?)?;
    }

    Some(GeneralAssessmentState {
        both,
        upper,
        lower,
        notes,
    })
}

fn normalize_assessment_scope(scope: &str, value: &Value) -> Option<BTreeMap<String, String>> {
    let obj = value.as_object()?;
    let mut result = BTreeMap::new();
    for (group, selected_val) in obj {
        let selected = selected_val.as_str()?;
        let allowed = allowed_quick_diagnosis_options(scope, group)?;
        if !allowed.contains(&selected) {
            return None;
        }
        result.insert(group.clone(), selected.to_owned());
    }
    Some(result)
}

fn validate_assessment_note(value: &Value) -> Option<String> {
    let s = value.as_str()?;
    if s.encode_utf16().count() > 500 {
        return None;
    }
    Some(s.to_owned())
}

fn allowed_quick_diagnosis_options(scope: &str, group: &str) -> Option<&'static [&'static str]> {
    match scope {
        "both" => match group {
            "gingiva" => Some(&["healthy", "localized", "generalized"]),
            "calculus" => Some(&["none", "light", "moderate", "heavy"]),
            "plaque" => Some(&["low", "moderate", "high"]),
            "oral-hygiene" => Some(&["good", "fair", "poor"]),
            "angle" => Some(&["class-i", "class-ii-1", "class-ii-2", "class-iii"]),
            "overjet" => Some(&["normal", "increased", "reverse"]),
            "overbite" => Some(&["normal", "deep", "open"]),
            "crossbite" => Some(&["present"]),
            "midline" => Some(&["deviated"]),
            _ => None,
        },
        "upper" | "lower" => match group {
            "crowding" | "spacing" => Some(&["mild", "moderate", "severe"]),
            "narrow" | "asymmetry" => Some(&["present"]),
            _ => None,
        },
        _ => None,
    }
}

fn condition_concept(condition: &str) -> &str {
    match condition {
        "existing" => "restoration",
        "inlayOnlay" => "inlay-onlay",
        "planned" => "treatment",
        other => other,
    }
}

fn condition_kind(condition: &str) -> &'static str {
    match condition {
        "existing" | "inlayOnlay" => "restoration",
        "planned" => "procedure",
        _ => "condition",
    }
}

fn condition_status(condition: &str) -> &'static str {
    match condition {
        "existing" | "inlayOnlay" => "existing",
        "planned" => "planned",
        "watch" => "monitoring",
        _ => "observed",
    }
}

fn default_marker_target(marker: &str) -> &'static str {
    match marker {
        "caries" | "crown" | "fracture" => "crown",
        "rootCanal" | "periapical" => "root",
        _ => "tooth",
    }
}

fn marker_kind(marker: &str) -> &'static str {
    match marker {
        "implant" | "crown" => "prosthesis",
        "rootCanal" | "extraction" => "procedure",
        _ => "condition",
    }
}

fn marker_status(marker: &str) -> &'static str {
    match marker {
        "implant" | "crown" | "rootCanal" => "existing",
        "extraction" => "planned",
        _ => "observed",
    }
}

fn dentition_for_tooth(tooth: &str) -> &'static str {
    match tooth.as_bytes().first().copied() {
        Some(b) if b > b'4' => "primary",
        _ => "adult",
    }
}

fn find_arch(tooth: &str) -> Option<&'static [&'static str]> {
    ARCHES.iter().copied().find(|arch| arch.contains(&tooth))
}

fn is_tooth(value: &str) -> bool {
    find_arch(value).is_some()
}

fn is_surface_for_tooth(tooth: &str, surface: &str) -> bool {
    if matches!(surface, "M" | "D" | "B" | "L") {
        return true;
    }
    match tooth.as_bytes().get(1).copied() {
        Some(b) if b <= b'3' => surface == "I",
        Some(_) => surface == "O",
        None => false,
    }
}

fn is_contiguous_span(teeth: &[String]) -> bool {
    let Some(first) = teeth.first() else {
        return false;
    };
    let Some(arch) = find_arch(first) else {
        return false;
    };

    let mut indexes = Vec::with_capacity(teeth.len());
    for tooth in teeth {
        let Some(idx) = arch
            .iter()
            .position(|candidate| *candidate == tooth.as_str())
        else {
            return false;
        };
        indexes.push(idx);
    }
    indexes.sort_unstable();
    indexes.windows(2).all(|pair| pair[1] == pair[0] + 1)
}

fn is_valid_token(value: &str, max_len: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_len
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn odontogram_v2_validation_and_v1_migration() {
        let v2 = json!({
            "version": 2,
            "entries": [
                {
                    "id": "entry-1",
                    "conceptId": "caries",
                    "kind": "condition",
                    "status": "observed",
                    "target": {
                        "scope": "surface",
                        "teeth": ["16"],
                        "surface": "O",
                        "dentition": "adult"
                    },
                    "attributes": { "severity": "moderate" }
                },
                {
                    "id": "span-1",
                    "conceptId": "bridge",
                    "kind": "prosthesis",
                    "status": "existing",
                    "target": {
                        "scope": "span",
                        "teeth": ["15", "16", "17"],
                        "dentition": "adult"
                    }
                }
            ],
            "generalAssessment": {
                "both": { "gingiva": "healthy", "angle": "class-i" },
                "upper": { "crowding": "mild" },
                "lower": {},
                "notes": { "both": "Good", "upper": "", "lower": "" }
            }
        });
        let normalized = serde_json::to_value(normalize_odontogram_data(&v2).unwrap()).unwrap();
        assert_eq!(normalized["version"], 2);
        assert_eq!(normalized["entries"].as_array().unwrap().len(), 2);

        // Reject invalid surface for anterior tooth (11 takes I, not O)
        let bad_surface = json!({
            "version": 2,
            "entries": [{
                "id": "e1",
                "conceptId": "caries",
                "kind": "condition",
                "status": "observed",
                "target": { "scope": "surface", "teeth": ["11"], "surface": "O" }
            }],
            "generalAssessment": { "both": {}, "upper": {}, "lower": {} }
        });
        assert!(normalize_odontogram_data(&bad_surface).is_none());

        // Reject non-contiguous bridge span
        let bad_span = json!({
            "version": 2,
            "entries": [{
                "id": "e1",
                "conceptId": "bridge",
                "kind": "prosthesis",
                "status": "existing",
                "target": { "scope": "span", "teeth": ["14", "16"] }
            }],
            "generalAssessment": { "both": {}, "upper": {}, "lower": {} }
        });
        assert!(normalize_odontogram_data(&bad_span).is_none());

        // Migrate v1 snapshot cleanly
        let v1 = json!({
            "version": 1,
            "surfaceState": { "16.O": "caries" },
            "markerState": { "16.rootCanal": true },
            "bridges": [{ "dentition": "adult", "teeth": ["15", "16"] }],
            "quickDiagnosis": { "both": {}, "upper": {}, "lower": {} }
        });
        let migrated = serde_json::to_value(normalize_odontogram_data(&v1).unwrap()).unwrap();
        assert_eq!(migrated["version"], 2);
        assert_eq!(migrated["entries"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn normalizes_v2_odontogram_and_rejects_malformed_snapshots() {
        let valid_v2 = json!({
            "version": 2,
            "entries": [
                {
                    "id": "entry-1",
                    "conceptId": "caries",
                    "kind": "condition",
                    "status": "observed",
                    "target": {
                        "scope": "surface",
                        "teeth": ["16"],
                        "surface": "O",
                        "dentition": "adult"
                    },
                    "attributes": {
                        "severity": "deep",
                        "depthMm": 3,
                        "verified": true
                    }
                },
                {
                    "id": "entry-2",
                    "conceptId": "bridge",
                    "kind": "prosthesis",
                    "status": "existing",
                    "target": {
                        "scope": "span",
                        "teeth": ["13", "12", "11"]
                    }
                }
            ],
            "generalAssessment": {
                "both": { "gingiva": "healthy", "oral-hygiene": "good" },
                "upper": { "crowding": "mild" },
                "lower": {}
            }
        });

        let normalized = normalize_odontogram_data(&valid_v2).unwrap();
        assert_eq!(normalized.version, 2);
        assert_eq!(normalized.entries.len(), 2);
        assert_eq!(normalized.general_assessment.notes.both, "");

        let serialized = serde_json::to_value(&normalized).unwrap();
        assert_eq!(serialized["entries"][0]["target"]["surface"], "O");
        assert!(serialized["entries"][0]["target"].get("region").is_none());
        assert!(serialized["entries"][1].get("attributes").is_none());
        assert!(
            serialized["entries"][1]["target"]
                .get("dentition")
                .is_none()
        );

        // Non-contiguous span must fail
        let bad_span = json!({
            "version": 2,
            "entries": [{
                "id": "b1",
                "conceptId": "bridge",
                "kind": "prosthesis",
                "status": "existing",
                "target": { "scope": "span", "teeth": ["14", "11"] }
            }],
            "generalAssessment": { "both": {}, "upper": {}, "lower": {} }
        });
        assert!(normalize_odontogram_data(&bad_span).is_none());

        // Incisor with occlusal surface must fail (anterior teeth use "I", not "O")
        let bad_surface = json!({
            "version": 2,
            "entries": [{
                "id": "s1",
                "conceptId": "caries",
                "kind": "condition",
                "status": "observed",
                "target": { "scope": "surface", "teeth": ["11"], "surface": "O" }
            }],
            "generalAssessment": { "both": {}, "upper": {}, "lower": {} }
        });
        assert!(normalize_odontogram_data(&bad_surface).is_none());
    }

    #[test]
    fn a_whole_mouth_of_periodontal_readings_fits() {
        let readings = |extra: usize| {
            let mut all = serde_json::Map::new();
            for site in ["MB", "B", "DB", "ML", "L", "DL"] {
                for key in ["pd", "gm", "bop", "plaque", "pus"] {
                    all.insert(format!("{site}.{key}"), json!("1"));
                }
            }
            for index in 0..extra {
                all.insert(format!("more{index}"), json!("0"));
            }
            all
        };
        let chart = |extra| {
            let entries: Vec<_> = ADULT_UPPER_TEETH
                .iter()
                .chain(ADULT_LOWER_TEETH)
                .map(|tooth| {
                    json!({
                        "id": format!("perio:{tooth}"), "conceptId": "periodontal", "kind": "condition", "status": "observed",
                        "target": { "scope": "tooth", "teeth": [tooth], "dentition": "adult" },
                        "attributes": readings(extra)
                    })
                })
                .collect();
            json!({ "version": 2, "entries": entries, "generalAssessment": { "both": {}, "upper": {}, "lower": {} } })
        };
        assert_eq!(
            normalize_odontogram_data(&chart(2)).unwrap().entries.len(),
            32
        );
        assert!(normalize_odontogram_data(&chart(7)).is_none());
    }

    #[test]
    fn migrates_v1_legacy_odontogram_to_v2() {
        let v1 = json!({
            "version": 1,
            "surfaceState": { "11.I": "caries" },
            "anatomyState": { "16.crown": "inlayOnlay" },
            "markerState": { "36.rootCanal": true, "46.missing": true },
            "bridges": [{ "dentition": "adult", "teeth": ["12", "11"] }],
            "quickDiagnosis": {
                "both": { "calculus": "light" },
                "upper": {},
                "lower": { "narrow": "present" },
                "notes": { "both": "ok", "upper": "", "lower": "tight" }
            }
        });

        let migrated = normalize_odontogram_data(&v1).unwrap();
        assert_eq!(migrated.version, 2);
        assert_eq!(migrated.entries.len(), 5);
        assert_eq!(migrated.entries[0].id, "surface:11:I");
        assert_eq!(migrated.entries[1].id, "region:16:crown:condition");
        assert_eq!(migrated.entries[1].concept_id, "inlay-onlay");
        assert_eq!(migrated.entries[4].id, "bridge:adult:12-11");
        assert_eq!(migrated.general_assessment.notes.lower, "tight");
    }

    #[test]
    fn a_note_may_hold_five_hundred_vietnamese_characters() {
        let chart = |note: String| {
            let mut data = serde_json::to_value(OdontogramData::empty()).unwrap();
            data["generalAssessment"]["notes"]["both"] = json!(note);
            normalize_odontogram_data(&data)
        };
        assert!(chart("ệ".repeat(500)).is_some());
        assert!(chart("ệ".repeat(501)).is_none());
    }
}
