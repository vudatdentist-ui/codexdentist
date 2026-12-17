use crate::{Markup, html};

// Lucide 1.85.0, see LUCIDE-LICENSE. Only fixed SVG geometry is emitted.
pub fn icon(key: &str) -> Markup {
    let body = match key {
        "/dashboard" => {
            r#"<circle cx="12" cy="12" r="4" />  <path d="M12 2v2" />  <path d="M12 20v2" />  <path d="m4.93 4.93 1.41 1.41" />  <path d="m17.66 17.66 1.41 1.41" />  <path d="M2 12h2" />  <path d="M20 12h2" />  <path d="m6.34 17.66-1.41 1.41" />  <path d="m19.07 4.93-1.41 1.41" />"#
        }
        "/schedule" => {
            r#"<path d="M8 2v3" />  <path d="M16 2v3" />  <rect x="3" y="3" width="18" height="18" rx="2" />  <path d="M3 9h18" />  <path d="M8 13h.01" />  <path d="M12 13h.01" />  <path d="M16 13h.01" />  <path d="M8 17h.01" />  <path d="M12 17h.01" />  <path d="M16 17h.01" />"#
        }
        "/patients" => {
            r#"<path d="M12 5v16" />  <path d="M20.001 19A2 2 0 0022 17V5a2 2 0 00-1.999-2L16 3.002A5 5 0 0012 5a5 5 0 00-4-2H4a2 2 0 00-2 2v12a2 2 0 001.999 2H8a5 5 0 014 2 5 5 0 014-2z" />"#
        }
        "/journey" => {
            r#"<path d="M9 5h8.5a1 1 0 010 7h-11a1 1 0 000 7H15" />  <circle cx="18" cy="19" r="3" />  <circle cx="6" cy="5" r="3" />"#
        }
        "/billing" => {
            r#"<path d="M12 17V7" />  <path d="M16 8h-6a2 2 0 0 0 0 4h4a2 2 0 0 1 0 4H8" />  <path d="M4 3a1 1 0 0 1 1-1 1.3 1.3 0 0 1 .7.2l.933.6a1.3 1.3 0 0 0 1.4 0l.934-.6a1.3 1.3 0 0 1 1.4 0l.933.6a1.3 1.3 0 0 0 1.4 0l.933-.6a1.3 1.3 0 0 1 1.4 0l.934.6a1.3 1.3 0 0 0 1.4 0l.933-.6A1.3 1.3 0 0 1 19 2a1 1 0 0 1 1 1v18a1 1 0 0 1-1 1 1.3 1.3 0 0 1-.7-.2l-.933-.6a1.3 1.3 0 0 0-1.4 0l-.934.6a1.3 1.3 0 0 1-1.4 0l-.933-.6a1.3 1.3 0 0 0-1.4 0l-.933.6a1.3 1.3 0 0 1-1.4 0l-.934-.6a1.3 1.3 0 0 0-1.4 0l-.933.6a1.3 1.3 0 0 1-.7.2 1 1 0 0 1-1-1z" />"#
        }
        "/accounting" => {
            r#"<path d="M3 11h3.75a2 2 0 0 1 1.6.8l.45.6a4 4 0 0 0 6.4 0l.45-.6a2 2 0 0 1 1.6-.8H21" />  <path d="M3 7h18" />  <rect x="3" y="3" width="18" height="18" rx="2" />"#
        }
        "/crm" => {
            r#"<path d="M19.414 14.414C21 12.828 22 11.5 22 9.5a5.5 5.5 0 0 0-9.591-3.676.6.6 0 0 1-.818.001A5.5 5.5 0 0 0 2 9.5c0 2.3 1.5 4 3 5.5l5.535 5.362a2 2 0 0 0 2.879.052 2.12 2.12 0 0 0-.004-3 2.124 2.124 0 1 0 3-3 2.124 2.124 0 0 0 3.004 0 2 2 0 0 0 0-2.828l-1.881-1.882a2.41 2.41 0 0 0-3.409 0l-1.71 1.71a2 2 0 0 1-2.828 0 2 2 0 0 1 0-2.828l2.823-2.762" />"#
        }
        "/inventory" => {
            r#"<path d="M11 21.73a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16V8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73z" />  <path d="M12 22V12" />  <polyline points="3.29 7 12 12 20.71 7" />  <path d="m7.5 4.27 9 5.15" />"#
        }
        "/pharmacy" => {
            r#"<path d="m10.5 20.5 10-10a4.95 4.95 0 1 0-7-7l-10 10a4.95 4.95 0 1 0 7 7Z" />  <path d="m8.5 8.5 7 7" />"#
        }
        "/forms" => {
            r#"<path d="M10.5 22H6a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.706.706l3.588 3.588A2.4 2.4 0 0 1 20 8v6" />  <path d="M14 2v5a1 1 0 0 0 1 1h5" />  <path d="m14 20 2 2 4-4" />"#
        }
        "/staff" => {
            r#"<path d="M18 21a8 8 0 0 0-16 0" />  <circle cx="10" cy="8" r="5" />  <path d="M22 20c0-3.37-2-6.5-4-8a5 5 0 0 0-.45-8.3" />"#
        }
        "/services" => {
            r#"<path d="M10 12h4" />  <path d="M10 8h4" />  <path d="M14 21v-3a2 2 0 0 0-4 0v3" />  <path d="M6 10H4a2 2 0 0 0-2 2v7a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V9a2 2 0 0 0-2-2h-2" />  <path d="M6 21V5a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v16" />"#
        }
        "/employee-app" => r#"<circle cx="12" cy="8" r="5" />  <path d="M20 21a8 8 0 0 0-16 0" />"#,
        "/learning" => {
            r#"<path d="M21.42 10.922a1 1 0 0 0-.019-1.838L12.83 5.18a2 2 0 0 0-1.66 0L2.6 9.08a1 1 0 0 0 0 1.832l8.57 3.908a2 2 0 0 0 1.66 0z" />  <path d="M22 10v6" />  <path d="M6 12.5V16a6 3 0 0 0 12 0v-3.5" />"#
        }
        "/community" => {
            r#"<path d="M16 10a2 2 0 0 1-2 2H6.828a2 2 0 0 0-1.414.586l-2.202 2.202A.71.71 0 0 1 2 14.286V4a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z" />  <path d="M20 9a2 2 0 0 1 2 2v10.286a.71.71 0 0 1-1.212.502l-2.202-2.202A2 2 0 0 0 17.172 19H10a2 2 0 0 1-2-2v-1" />"#
        }
        "/settings" => {
            r#"<path d="M10 5H3" />  <path d="M12 19H3" />  <path d="M14 3v4" />  <path d="M16 17v4" />  <path d="M21 12h-9" />  <path d="M21 19h-5" />  <path d="M21 5h-7" />  <path d="M8 10v4" />  <path d="M8 12H3" />"#
        }
        "/reports" => {
            r#"<path d="M3 3v16a2 2 0 0 0 2 2h16" />  <path d="M18 17V9" />  <path d="M13 17V5" />  <path d="M8 17v-3" />"#
        }
        "/lab" => {
            r#"<path d="M14 2v6a2 2 0 0 0 .245.96l5.51 10.08A2 2 0 0 1 18 22H6a2 2 0 0 1-1.755-2.96l5.51-10.08A2 2 0 0 0 10 8V2" />  <path d="M6.453 15h11.094" />  <path d="M8.5 2h7" />"#
        }
        "/sterilization" => {
            r#"<path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z" />  <path d="m9 12 2 2 4-4" />"#
        }
        "/notifications" => {
            r#"<path d="M10.268 21a2 2 0 0 0 3.464 0" />  <path d="M3.262 15.326A1 1 0 0 0 4 17h16a1 1 0 0 0 .74-1.673C19.41 13.956 18 12.499 18 8A6 6 0 0 0 6 8c0 4.499-1.411 5.956-2.738 7.326" />"#
        }
        "/tasks" => {
            r#"<rect width="8" height="4" x="8" y="2" rx="1" ry="1" />  <path d="M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2" />  <path d="M12 11h4" />  <path d="M12 16h4" />  <path d="M8 11h.01" />  <path d="M8 16h.01" />"#
        }
        "/clinics" => {
            r#"<path d="M20 10c0 4.993-5.539 10.193-7.399 11.799a1 1 0 0 1-1.202 0C9.539 20.193 4 14.993 4 10a8 8 0 0 1 16 0" />  <circle cx="12" cy="10" r="3" />"#
        }
        "search" => r#"<path d="m21 21-4.34-4.34" />  <circle cx="11" cy="11" r="8" />"#,
        "down" => r#"<path d="m6 9 6 6 6-6" />"#,
        "logout" => {
            r#"<path d="m16 17 5-5-5-5" />  <path d="M21 12H9" />  <path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4" />"#
        }
        "menu" => r#"<path d="M4 5h16" />  <path d="M4 12h16" />  <path d="M4 19h16" />"#,
        "edit" => {
            r#"<path d="M12 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7"/><path d="m17 3 4 4-10 10-5 1 1-5z"/>"#
        }
        "add" => {
            r#"<path d="M2 21a8 8 0 0 1 13.292-6" />  <circle cx="10" cy="8" r="5" />  <path d="M19 16v6" />  <path d="M22 19h-6" />"#
        }
        _ => return html! {},
    };
    html! {svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"{(maud::PreEscaped(body))}}
}
pub fn brand() -> Markup {
    maud::PreEscaped(r##"<svg width="38" height="38" aria-hidden="true" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" fill="none">
  <rect width="512" height="512" rx="104" fill="#234936"/>
  <path d="M116 126h113c25 0 43 10 43 34v232c-18-17-36-24-61-24h-95V126Z" stroke="#F6F3E8" stroke-width="18" stroke-linejoin="round"/>
  <path d="M272 160c0-24 18-34 43-34h81v242h-81c-19 0-33 8-43 24" stroke="#F6F3E8" stroke-width="18" stroke-linejoin="round"/>
  <path d="M181 209c-21-8-38 7-33 32l11 54c3 14 12 15 16 0l5-20c2-8 9-8 11 0l5 20c4 15 13 14 16 0l11-54c5-25-12-40-33-32l-5 2-4-2Z" stroke="#F6F3E8" stroke-width="11" stroke-linejoin="round"/>
  <path d="M316 204h38m-38 43h38m-38 43h25" stroke="#D0DDBF" stroke-width="13" stroke-linecap="round"/>
</svg>"##.into())
}
