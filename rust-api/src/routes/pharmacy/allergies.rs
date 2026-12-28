//! Medicines a patient's medical alerts speak against. The word list is shared with the
//! prescription form, which warns while the medicine is being chosen.
use crate::error::{ApiError, ApiResult};
use crate::input::fold_vietnamese_char;
use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DrugKnowledge {
    /// How an alert starts that says there is no allergy.
    no_allergy: Vec<String>,
    /// Words in a medicine's name that say nothing about what it is.
    ignored_words: Vec<String>,
    classes: Vec<DrugClass>,
}

#[derive(Deserialize)]
struct DrugClass {
    words: Vec<String>,
}

fn knowledge() -> ApiResult<&'static DrugKnowledge> {
    static KNOWLEDGE: OnceLock<Option<DrugKnowledge>> = OnceLock::new();
    KNOWLEDGE
        .get_or_init(|| {
            serde_json::from_str(include_str!("../../../../contracts/drug-classes.json")).ok()
        })
        .as_ref()
        .ok_or(ApiError::ServiceUnavailable)
}

fn fold(text: &str) -> String {
    text.chars()
        .map(fold_vietnamese_char)
        .flat_map(char::to_lowercase)
        .collect()
}

/// The medicines that share a name or a class with one of the alerts, as `medicine: alert`.
pub(super) fn conflicts(alerts: &[String], drugs: &[String]) -> ApiResult<Vec<String>> {
    let known = knowledge()?;
    let mentions = |text: &str, words: &[String]| words.iter().any(|word| text.contains(word));
    let mut found = Vec::new();
    for alert in alerts {
        let told = fold(alert);
        if known
            .no_allergy
            .iter()
            .any(|start| told.trim().starts_with(start.as_str()))
        {
            continue;
        }
        for drug in drugs {
            let name = fold(drug);
            let named = name
                .split(|ch: char| !ch.is_ascii_alphabetic())
                .filter(|word| word.len() >= 5)
                .any(|word| {
                    told.contains(word) && !known.ignored_words.iter().any(|skip| skip == word)
                });
            let same_class = known
                .classes
                .iter()
                .any(|class| mentions(&told, &class.words) && mentions(&name, &class.words));
            if named || same_class {
                found.push(format!("{drug}: {alert}"));
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(alert: &str, drug: &str) -> bool {
        conflicts(&[alert.to_owned()], &[drug.to_owned()]).is_ok_and(|found| !found.is_empty())
    }

    #[test]
    fn a_medicine_of_the_same_class_conflicts() {
        assert!(check("Dị ứng Penicillin", "Amoxicillin 500mg"));
        assert!(check("Dị ứng penicillin", "Penicillin V"));
        assert!(check("Aspirin", "Ibuprofen 400mg"));
        assert!(check("dị ứng thuốc tê", "Lidocaine 2%"));
        assert!(check("Dị ứng Tranexamic", "Tranexamic acid"));
    }

    #[test]
    fn other_alerts_and_medicines_do_not() {
        assert!(!check("Dị ứng Penicillin", "Paracetamol 500mg"));
        assert!(!check("Tăng huyết áp", "Amoxicillin"));
        assert!(!check("Không dị ứng penicillin", "Amoxicillin"));
        assert!(!check("Chưa ghi nhận dị ứng thuốc", "Lidocaine"));
        assert!(!check("Dị ứng vitamin C", "Vitamin B12"));
    }
}
