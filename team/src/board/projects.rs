use super::*;
pub(super) fn routes() -> Router<App> {
    Router::new()
        .route(
            "/projects.js",
            get(|| async {
                (
                    [("content-type", "text/javascript; charset=utf-8")],
                    include_str!("../../web/projects.js"),
                )
            }),
        )
        .route(
            "/projects.css",
            get(|| async {
                (
                    [("content-type", "text/css; charset=utf-8")],
                    include_str!("../../web/projects.css"),
                )
            }),
        )
}
