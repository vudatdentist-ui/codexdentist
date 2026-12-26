use crate::error::{ApiError, ApiResult};
use crate::permissions::{AppRole, ViewKey, has_any_role};
use crate::session::AuthContext;
use serde::Serialize;

const MUTABLE_INVENTORY_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::FrontDesk,
];

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryMutationResponse {
    pub ok: bool,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_hand_quantity: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub po_no: Option<String>,
}

pub(super) fn can_mutate_inventory(auth: &AuthContext) -> bool {
    has_any_role(auth.session.role_context(), MUTABLE_INVENTORY_ROLES)
}

pub(super) fn require_inventory_mutation(auth: &AuthContext) -> ApiResult<()> {
    auth.require_view(ViewKey::Inventory)?;
    if !can_mutate_inventory(auth) {
        return Err(ApiError::Forbidden);
    }
    Ok(())
}

pub(super) fn resolve_inventory_clinic_id(
    auth: &AuthContext,
    primary: Option<&str>,
    secondary: Option<&str>,
) -> Option<String> {
    for candidate in [
        primary,
        secondary,
        auth.session.active_clinic_id.as_deref(),
        auth.accessible_clinic_ids.first().map(String::as_str),
    ] {
        if let Some(id) = candidate.map(str::trim).filter(|s| !s.is_empty()) {
            return Some(id.to_owned());
        }
    }
    None
}
