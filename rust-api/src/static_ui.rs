use crate::error::ApiError;
use axum::Router;
use axum::extract::Request;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, HOST};
use axum::http::{HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use std::path::Path;
use tower::ServiceExt;
use tower_http::services::{ServeDir, ServeFile};

pub fn attach_static_ui<S>(router: Router<S>, static_dir: &Path) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    let index_file = static_dir.join("index.html");
    let static_service = ServeDir::new(static_dir).fallback(ServeFile::new(index_file));

    router.fallback(move |req: Request| {
        let service = static_service.clone();
        async move { serve_spa_or_asset(service, req).await }
    })
}

/// The page written at build time for a public address, if it has one. The root
/// address of a service host such as `docs.` belongs to that service instead.
fn public_page(path: &str, host: Option<&str>) -> Option<&'static str> {
    match path.trim_end_matches('/') {
        "" if host.is_some_and(|host| {
            ["docs.", "odontogram.", "demo."]
                .iter()
                .any(|service| host.starts_with(service))
        }) =>
        {
            None
        }
        "" => Some("/pages/home.html"),
        "/docs" => Some("/pages/docs.html"),
        "/features" => Some("/pages/features.html"),
        "/odontogram" => Some("/pages/odontogram.html"),
        "/signup" => Some("/pages/signup.html"),
        _ => None,
    }
}

async fn serve_spa_or_asset(service: ServeDir<ServeFile>, mut req: Request) -> Response {
    let path = req.uri().path().to_owned();
    if path == "/api" || path.starts_with("/api/") {
        return ApiError::NotFound.into_response();
    }
    let host = req.headers().get(HOST).and_then(|host| host.to_str().ok());
    if let Some(page) = public_page(&path, host) {
        // A build without these pages still answers with the application shell.
        *req.uri_mut() = Uri::from_static(page);
    }

    match service.oneshot(req).await {
        Ok(res) => {
            let mut response = res.into_response();
            let is_html = response
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|ct| ct.starts_with("text/html"));

            if is_html {
                response.headers_mut().insert(
                    CACHE_CONTROL,
                    HeaderValue::from_static("no-cache, no-store, must-revalidate"),
                );
            } else if path.starts_with("/assets/") {
                response.headers_mut().insert(
                    CACHE_CONTROL,
                    HeaderValue::from_static("public, max-age=31536000, immutable"),
                );
            }
            response
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use axum::body::{Body, to_bytes};
    use axum::http::header::CONTENT_TYPE;
    use std::fs;

    #[test]
    fn public_addresses_open_their_prepared_page() {
        assert_eq!(
            public_page("/", Some("clinic.test")),
            Some("/pages/home.html")
        );
        assert_eq!(public_page("/docs/", None), Some("/pages/docs.html"));
        assert_eq!(public_page("/", Some("docs.clinic.test")), None);
        assert_eq!(public_page("/dashboard", None), None);
        assert_eq!(public_page("/docs/other", None), None);
    }

    #[tokio::test]
    async fn serves_static_assets_spa_fallback_and_json_404_for_api() {
        let unique = format!("codexdentist_static_ui_test_{}", std::process::id());
        let temp_dir = std::env::temp_dir().join(unique);
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(temp_dir.join("assets")).unwrap();
        fs::create_dir_all(temp_dir.join("icons")).unwrap();
        fs::create_dir_all(temp_dir.join("fonts")).unwrap();
        fs::create_dir_all(temp_dir.join("odontogram-assets")).unwrap();

        fs::write(
            temp_dir.join("index.html"),
            "<!doctype html><html><body>SPA</body></html>",
        )
        .unwrap();
        fs::write(temp_dir.join("assets/app.js"), "console.log('ok');").unwrap();
        fs::write(
            temp_dir.join("manifest.webmanifest"),
            r#"{"name":"CodexDentist"}"#,
        )
        .unwrap();
        fs::write(temp_dir.join("icons/icon.png"), b"\x89PNG\r\n\x1a\n").unwrap();
        fs::write(temp_dir.join("fonts/inter.woff2"), b"wOF2").unwrap();
        fs::write(
            temp_dir.join("odontogram-assets/tooth.svg"),
            "<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>",
        )
        .unwrap();

        let app: Router = attach_static_ui(Router::new(), &temp_dir);

        // 1. Static JS asset
        let js_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/assets/app.js")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(js_res.status(), StatusCode::OK);
        let js_ct = js_res
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            js_ct.contains("javascript"),
            "expected javascript MIME type, got {js_ct}"
        );

        // 2. Manifest webmanifest
        let manifest_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/manifest.webmanifest")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(manifest_res.status(), StatusCode::OK);
        let manifest_ct = manifest_res
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            manifest_ct.contains("manifest+json") || manifest_ct.contains("json"),
            "expected manifest MIME type, got {manifest_ct}"
        );

        // 3. Icon, font, odontogram SVG
        let png_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/icons/icon.png")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(png_res.status(), StatusCode::OK);
        assert_eq!(
            png_res
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("image/png")
        );

        let font_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/fonts/inter.woff2")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(font_res.status(), StatusCode::OK);
        assert_eq!(
            font_res
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("font/woff2")
        );

        let svg_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/odontogram-assets/tooth.svg")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(svg_res.status(), StatusCode::OK);
        assert_eq!(
            svg_res
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("image/svg+xml")
        );

        // 4. SPA client-side route falls back to index.html
        let spa_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/patients/pat_123")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(spa_res.status(), StatusCode::OK);
        let spa_body = to_bytes(spa_res.into_body(), 64 * 1024).await.unwrap();
        assert!(
            String::from_utf8(spa_body.to_vec())
                .unwrap()
                .contains("SPA")
        );

        // 5. Unknown /api/* route returns JSON 404, never index.html
        let api_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/does-not-exist")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(api_res.status(), StatusCode::NOT_FOUND);
        let api_body = to_bytes(api_res.into_body(), 64 * 1024).await.unwrap();
        let parsed: serde_json::Value = serde_json::from_slice(&api_body).unwrap();
        assert_eq!(parsed["error"], "not_found");

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
