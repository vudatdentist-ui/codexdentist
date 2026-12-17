use axum::{
    extract::Path,
    http::StatusCode,
    response::{IntoResponse, Response},
};

// Only licensed, embedded illustrations can be served, never arbitrary filesystem paths.
macro_rules! variants {
 ($base:literal,$($suffix:literal),*) => {
  [$( (concat!($base,$suffix,".svg"),include_bytes!(concat!("teeth/",$base,$suffix,".svg")).as_slice()) ),*]
 };
}
macro_rules! tooth {
    ($base:literal) => {
        variants!(
            $base,
            "",
            "-implant",
            "-crown",
            "-rootCanal",
            "-pulpitis",
            "-periodontitis",
            "-periapical",
            "-extraction"
        )
    };
}
pub fn illustrations() -> impl Iterator<Item = (&'static str, &'static [u8])> {
    [
        tooth!("11-adult"),
        tooth!("13-adult"),
        tooth!("14-adult"),
        tooth!("16-adult"),
        tooth!("11-primary"),
        tooth!("13-primary"),
        tooth!("14-primary"),
    ]
    .into_iter()
    .flatten()
}
pub async fn asset(Path(name): Path<String>) -> Response {
    for (key, bytes) in illustrations() {
        if key == name {
            return ([("content-type", "image/svg+xml")], bytes).into_response();
        }
    }
    StatusCode::NOT_FOUND.into_response()
}
pub fn illustration(number: u8, marker: &str) -> String {
    let shape = match number % 10 {
        1 | 2 => 11,
        3 => 13,
        4 | 5 => 14,
        _ => 16,
    };
    let arch = if number >= 50 { "primary" } else { "adult" };
    let variant = match marker {
        "implant" | "crown" | "rootCanal" | "pulpitis" | "periodontitis" | "periapical"
        | "extraction" => format!("-{marker}"),
        _ => String::new(),
    };
    crate::views::asset(&format!("/teeth/{shape}-{arch}{variant}.svg"))
}
