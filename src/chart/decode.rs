use super::{ARCHES, LABELS, Value, area, assessment, blank, entry};
use std::collections::BTreeSet;

pub(super) fn read(text: &str) -> super::Result<Value> {
    let raw: Value = serde_json::from_str(text).map_err(|_| super::Failure::Invalid)?;
    if raw["version"] == 1
        && let Some(data) = convert(&raw)
    {
        return Ok(data);
    }
    Ok(raw)
}

fn number(s: &str) -> Option<u8> {
    let n = s.parse::<u8>().ok()?;
    (n.to_string() == s && ARCHES.iter().any(|a| a.contains(&n))).then_some(n)
}

fn convert(raw: &Value) -> Option<Value> {
    if raw.as_object()?.keys().any(|k| {
        !matches!(
            k.as_str(),
            "version"
                | "surfaceState"
                | "anatomyState"
                | "markerState"
                | "bridges"
                | "quickDiagnosis"
        )
    }) || raw.to_string().len() > 65536
    {
        return None;
    }
    let mut data = blank();
    let entries = data["entries"].as_array_mut()?;
    for (key, max) in [
        ("surfaceState", 260),
        ("anatomyState", 104),
        ("markerState", 520),
    ] {
        if key == "anatomyState" && raw.get(key).is_none() {
            continue;
        }
        let map = raw[key].as_object()?;
        if map.len() > max {
            return None;
        }
        for (address, value) in map {
            let (tooth, part) = address.split_once('.')?;
            let n = number(tooth)?;
            if key == "markerState" {
                if value != true || !LABELS.iter().any(|x| x.0 == part) {
                    return None;
                }
                entries.push(entry(n, part));
            } else {
                if matches!(part, "crown" | "root") != (key == "anatomyState") {
                    return None;
                }
                entries.push(area::finding(n, part, value.as_str()?).ok()?);
            }
        }
    }
    let spans = raw["bridges"].as_array()?;
    if spans.len() > 32 {
        return None;
    }
    let mut seen = BTreeSet::new();
    for span in spans {
        let teeth = span["teeth"].as_array()?;
        if teeth.len() < 2
            || teeth.len() > 16
            || span
                .as_object()?
                .keys()
                .any(|key| !matches!(key.as_str(), "id" | "dentition" | "teeth"))
        {
            return None;
        }
        let selected = teeth
            .iter()
            .map(|t| number(t.as_str()?))
            .collect::<Option<BTreeSet<_>>>()?;
        let arch = ARCHES
            .iter()
            .find(|a| selected.iter().all(|n| a.contains(n)))?;
        let ordered = arch
            .iter()
            .copied()
            .filter(|n| selected.contains(n))
            .collect::<Vec<_>>();
        let bridge = area::bridge(*ordered.first()?, *ordered.last()?).ok()?;
        if selected.len() != teeth.len()
            || bridge["target"]["teeth"].as_array()?.len() != teeth.len()
            || bridge["target"]["dentition"] != span["dentition"]
            || !seen.insert(bridge["id"].as_str()?.to_owned())
        {
            return None;
        }
        entries.push(bridge);
    }
    if entries.len() > 900 {
        return None;
    }
    let diagnosis = &raw["quickDiagnosis"];
    if !assessment::valid(diagnosis) {
        return None;
    }
    let general = data["generalAssessment"].as_object_mut()?;
    general.extend(diagnosis.as_object()?.clone());
    Some(data)
}

#[test]
fn reject_ambiguous_charts() {
    let base = serde_json::json!({"version":1,"surfaceState":{},"markerState":{},"bridges":[],"quickDiagnosis":{"upper":{},"lower":{},"both":{}}});
    assert_eq!(convert(&base), Some(blank()));
    for invalid in [
        serde_json::json!({"surfaceState":{"11.O":"existing"}}),
        serde_json::json!({"anatomyState":{"11.I":"watch"}}),
        serde_json::json!({"markerState":{"11.implant":false}}),
        serde_json::json!({"markerState":{"011.implant":true}}),
        serde_json::json!({"bridges":[{"dentition":"adult","teeth":["21","12"]}]}),
        serde_json::json!({"bridges":[{"dentition":"adult","teeth":["11","21","11"]}]}),
        serde_json::json!({"bridges":[{"dentition":"adult","teeth":["51","61"]}]}),
        serde_json::json!({"quickDiagnosis":{"upper":{"spacing":"unknown"},"lower":{},"both":{}}}),
        serde_json::json!({"unrecognized":"value"}),
    ] {
        let mut v = base.clone();
        v.as_object_mut()
            .unwrap()
            .extend(invalid.as_object().unwrap().clone());
        assert!(convert(&v).is_none());
    }
}
