use crate::error::{ApiError, ApiResult};
use crate::permissions::{AppRole, ViewKey, has_any_role};
use crate::session::AuthContext;
use serde::Serialize;

const MUTABLE_PHARMACY_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
];

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PharmacyMutationResponse {
    pub ok: bool,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prescription_no: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

pub(super) fn can_mutate_pharmacy(auth: &AuthContext) -> bool {
    has_any_role(auth.session.role_context(), MUTABLE_PHARMACY_ROLES)
}

pub(super) fn require_pharmacy_mutation(auth: &AuthContext) -> ApiResult<()> {
    auth.require_view(ViewKey::Pharmacy)?;
    if !can_mutate_pharmacy(auth) {
        return Err(ApiError::Forbidden);
    }
    Ok(())
}
