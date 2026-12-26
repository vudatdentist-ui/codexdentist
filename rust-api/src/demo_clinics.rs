//! Figures shown for the clinics of the public demonstration.

pub struct DemoClinicDefaults {
    pub doctors: usize,
    pub today_visits: u32,
    pub utilization: u32,
    pub production: u64,
    pub collection: u64,
    pub pending_claims: u32,
}
pub fn demo_clinic_defaults(clinic_id: &str) -> Option<DemoClinicDefaults> {
    match clinic_id {
        "hcm-q1" => Some(DemoClinicDefaults {
            doctors: 11,
            today_visits: 64,
            utilization: 86,
            production: 284_000_000,
            collection: 221_000_000,
            pending_claims: 18,
        }),
        "hn-tayho" => Some(DemoClinicDefaults {
            doctors: 8,
            today_visits: 43,
            utilization: 78,
            production: 176_000_000,
            collection: 149_000_000,
            pending_claims: 11,
        }),
        "dn-haichau" => Some(DemoClinicDefaults {
            doctors: 6,
            today_visits: 31,
            utilization: 72,
            production: 119_000_000,
            collection: 101_000_000,
            pending_claims: 7,
        }),
        "ct-ninhkieu" => Some(DemoClinicDefaults {
            doctors: 5,
            today_visits: 26,
            utilization: 69,
            production: 87_000_000,
            collection: 76_000_000,
            pending_claims: 4,
        }),
        _ => None,
    }
}
