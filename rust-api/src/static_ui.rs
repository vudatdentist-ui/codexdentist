use axum::Router;
use std::path::Path;
use tower_http::services::{ServeDir, ServeFile};

pub fn attach_static_ui<S>(router: Router<S>, static_dir: &Path) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    let index_file = static_dir.join("index.html");
    let spa_service = ServeDir::new(static_dir).fallback(ServeFile::new(index_file));
    router.fallback_service(spa_service)
}
