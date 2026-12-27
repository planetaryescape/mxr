//! Embedded SPA serving — bakes the contents of `clients/web/dist/` into the
//! binary at compile time and serves them at `/` with strict CSP.
//!
//! Only compiled when the `web-ui` cargo feature is enabled. The SPA must be
//! built first (`npm run build` in `clients/web/`) so the dist directory is
//! populated; if it isn't, the bridge serves a placeholder page that points
//! the operator at the build instructions.

use axum::{
    extract::Request,
    http::{header, HeaderValue, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use include_dir::{include_dir, Dir};

#[cfg(has_spa_dist)]
static SPA_DIST: Dir<'static> = include_dir!("$CARGO_MANIFEST_DIR/../../clients/web/dist");
#[cfg(not(has_spa_dist))]
static SPA_DIST: Dir<'static> = include_dir!("$CARGO_MANIFEST_DIR/spa-empty-dist");

/// Strict Content-Security-Policy for the SPA HTML response. Forbids inline
/// scripts (defends against XSS exfiltrating the localStorage bridge token),
/// allows same-origin XHR/WS, blocks framing.
const CSP: &str = "default-src 'self'; \
    script-src 'self'; \
    style-src 'self' 'unsafe-inline'; \
    img-src 'self' data: blob: https:; \
    font-src 'self' data:; \
    connect-src 'self' ws://127.0.0.1:* ws://localhost:*; \
    frame-ancestors 'none'; \
    base-uri 'none'; \
    form-action 'self'";

pub fn router<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/", get(index_handler))
        .fallback(get(fallback_handler))
}

async fn index_handler() -> Response {
    serve_path("index.html").unwrap_or_else(missing_dist_response)
}

async fn fallback_handler(req: Request) -> Response {
    let path = req.uri().path().trim_start_matches('/');
    if path.is_empty() {
        return index_handler().await;
    }
    if let Some(resp) = serve_path(path) {
        return resp;
    }
    if !is_app_route(path) {
        return StatusCode::NOT_FOUND.into_response();
    }
    serve_path("index.html").unwrap_or_else(missing_dist_response)
}

/// Client-side routes get the app shell. An unknown API path or a missing
/// hashed asset is a 404: a browser would otherwise run HTML as a script, and
/// an API caller would read a page as success.
fn is_app_route(path: &str) -> bool {
    !(path == "api" || path == "assets" || path.starts_with("api/") || path.starts_with("assets/"))
}

fn serve_path(path: &str) -> Option<Response> {
    if path.ends_with(".map") {
        return None;
    }
    let entry = SPA_DIST.get_file(path)?;
    let content = entry.contents();
    let mime = mime_guess::from_path(path)
        .first_or_octet_stream()
        .to_string();
    let mut response = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime.clone());
    if is_html(path, &mime) {
        response = response.header(header::CONTENT_SECURITY_POLICY, CSP);
    }
    if let Some(cache) = cache_control(path, &mime) {
        response = response.header(header::CACHE_CONTROL, cache);
    }
    response
        .body(axum::body::Body::from(content))
        .map(IntoResponse::into_response)
        .ok()
}

fn is_html(path: &str, mime: &str) -> bool {
    path.ends_with(".html") || mime.starts_with("text/html")
}

/// `path` is relative to the dist root. Vite content-hashes every file under
/// `assets/`, so those never change; HTML must be revalidated to pick up new
/// hashes after an upgrade.
fn cache_control(path: &str, mime: &str) -> Option<&'static str> {
    if is_html(path, mime) {
        Some("no-cache")
    } else if path.starts_with("assets/") {
        Some("public, max-age=31536000, immutable")
    } else {
        None
    }
}

fn missing_dist_response() -> Response {
    let body = include_str!("spa_placeholder.html");
    let mut response = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-cache");
    if let Ok(value) = HeaderValue::from_str(CSP) {
        response = response.header(header::CONTENT_SECURITY_POLICY, value);
    }
    response
        .body(axum::body::Body::from(body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
        .into_response()
}

#[allow(dead_code)]
pub(crate) fn _types_used(_: Uri) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn unknown_api_paths_and_missing_assets_are_not_found() {
        for path in [
            "/api/v1/mail/accounts",
            "/api",
            "/assets",
            "/assets/gone-123.js",
        ] {
            let request = Request::builder()
                .uri(path)
                .body(axum::body::Body::empty())
                .unwrap();
            assert_eq!(
                fallback_handler(request).await.status(),
                StatusCode::NOT_FOUND,
                "{path}"
            );
        }
        let route = Request::builder()
            .uri("/mail/inbox")
            .body(axum::body::Body::empty())
            .unwrap();
        assert_eq!(fallback_handler(route).await.status(), StatusCode::OK);
    }

    #[test]
    fn hashed_assets_are_immutable_and_html_is_revalidated() {
        assert_eq!(
            cache_control("assets/index-CR_4FzMq.js", "text/javascript"),
            Some("public, max-age=31536000, immutable")
        );
        assert_eq!(cache_control("index.html", "text/html"), Some("no-cache"));
        assert_eq!(cache_control("favicon.svg", "image/svg+xml"), None);
    }

    #[test]
    fn source_maps_are_never_served_and_csp_allows_https_images_only_without_wildcard_ws() {
        assert!(serve_path("assets/index.js.map").is_none());
        assert!(CSP.contains("img-src 'self' data: blob: https:;"));
        assert!(!CSP.contains("wss:;"));
        assert!(!CSP.contains("ws:;"));
    }

    #[test]
    fn csp_connect_sources_leave_out_ipv6_literals_which_browsers_reject() {
        let connect = CSP
            .split(';')
            .find_map(|directive| directive.trim().strip_prefix("connect-src "))
            .unwrap();
        let sources: Vec<_> = connect.split_whitespace().collect();
        assert!(sources.contains(&"'self'"));
        assert!(!sources.iter().any(|source| source.contains('[')));
    }
}
