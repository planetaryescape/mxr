use crate::{AppState, BridgeError};
use axum::{
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use mxr_core::MessageId;
use mxr_protocol::{Request, ResponseData, MAX_ATTACHMENT_CHUNK_BYTES, MAX_INLINE_IMAGE_BYTES};
use sha2::Digest;

const ALLOWED_TYPES: &[&str] = &[
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "image/avif",
    "image/bmp",
];

pub(crate) const IMMUTABLE_CACHE_CONTROL: &str = "private, max-age=86400, immutable";
pub(crate) const AUTH_VARY: &str = "Cookie, Authorization";

pub(crate) fn strong_etag(bytes: &[u8]) -> String {
    let digest = sha2::Sha256::digest(bytes);
    format!("\"{}\"", base16ct::lower::encode_string(&digest))
}

pub(crate) fn if_none_match_matches(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .any(|candidate| {
            candidate == "*" || candidate == etag || candidate.strip_prefix("W/") == Some(etag)
        })
}

pub(crate) fn response(
    request_headers: &HeaderMap,
    mime: Option<&str>,
    bytes: Vec<u8>,
) -> Response {
    let Some(mime) = mime
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .filter(|mime| ALLOWED_TYPES.contains(&mime.as_str()))
    else {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    };
    let etag = strong_etag(&bytes);
    if if_none_match_matches(request_headers, &etag) {
        return Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(header::ETAG, etag)
            .header(header::CACHE_CONTROL, IMMUTABLE_CACHE_CONTROL)
            .header(header::VARY, AUTH_VARY)
            .body(axum::body::Body::empty())
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    }
    Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::ETAG, etag)
        .header(header::CACHE_CONTROL, IMMUTABLE_CACHE_CONTROL)
        .header(header::VARY, AUTH_VARY)
        .header(header::CONTENT_DISPOSITION, "inline")
        .header("x-content-type-options", "nosniff")
        .header("content-security-policy", "default-src 'none'; sandbox")
        .body(axum::body::Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

pub(crate) async fn read(
    state: &AppState,
    headers: &HeaderMap,
    message_id: MessageId,
    source: String,
) -> Result<Response, BridgeError> {
    crate::ensure_authorized(headers, None, &state.config.auth_token)?;
    let mut bytes = Vec::new();
    let mut expected = None;
    let mut mime = None;
    loop {
        let offset = bytes.len() as u64;
        let response = crate::ipc_request(
            &state.config.socket_path,
            Request::ReadInlineImage {
                message_id: message_id.clone(),
                source: source.clone(),
                offset,
                length: MAX_ATTACHMENT_CHUNK_BYTES,
            },
        )
        .await?;
        let ResponseData::InlineImageChunk { chunk } = response else {
            return Err(BridgeError::UnexpectedResponse);
        };
        if chunk.offset != offset
            || chunk.total_length > MAX_INLINE_IMAGE_BYTES
            || expected.is_some_and(|size| size != chunk.total_length)
            || mime.as_ref().is_some_and(|mime| mime != &chunk.mime_type)
        {
            return Err(BridgeError::UnexpectedResponse);
        }
        let decoded = STANDARD
            .decode(chunk.data_base64)
            .map_err(|_| BridgeError::UnexpectedResponse)?;
        let remaining = chunk
            .total_length
            .checked_sub(offset)
            .ok_or(BridgeError::UnexpectedResponse)?;
        if decoded.len() as u64 != remaining.min(u64::from(MAX_ATTACHMENT_CHUNK_BYTES)) {
            return Err(BridgeError::UnexpectedResponse);
        }
        expected = Some(chunk.total_length);
        mime = Some(chunk.mime_type);
        bytes.extend_from_slice(&decoded);
        if bytes.len() as u64 == chunk.total_length {
            break;
        }
    }
    Ok(response(headers, mime.as_deref(), bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_and_unknown_types_are_refused() {
        let mut wildcard = HeaderMap::new();
        wildcard.insert(header::IF_NONE_MATCH, "*".parse().unwrap());
        for mime in [
            "text/html",
            "image/svg+xml",
            "application/xhtml+xml",
            "text/xml",
            "application/octet-stream",
            "image/png; charset=utf-8",
            "",
        ] {
            let response = response(&wildcard, Some(mime), b"<script>alert(1)</script>".to_vec());
            assert_eq!(
                response.status(),
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "{mime:?}"
            );
            assert!(response.headers().get(header::CONTENT_TYPE).is_none());
        }
        let missing = response(&HeaderMap::new(), None, b"img".to_vec());
        assert_eq!(missing.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }

    #[test]
    fn inline_image_sets_strong_etag_cache_headers_and_returns_304_on_match() {
        let bytes = b"\x89PNG sample image".to_vec();
        let expected_etag = strong_etag(&bytes);
        let ok = response(&HeaderMap::new(), Some("image/png"), bytes.clone());
        assert_eq!(ok.status(), StatusCode::OK);
        assert_eq!(ok.headers()[header::ETAG], expected_etag.as_str());
        assert_eq!(ok.headers()[header::CACHE_CONTROL], IMMUTABLE_CACHE_CONTROL);
        assert_eq!(ok.headers()[header::VARY], AUTH_VARY);
        assert_eq!(ok.headers()[header::CONTENT_DISPOSITION], "inline");
        assert_eq!(ok.headers()["x-content-type-options"], "nosniff");
        assert_eq!(
            ok.headers()["content-security-policy"],
            "default-src 'none'; sandbox"
        );

        for candidate in [
            expected_etag.clone(),
            format!("W/{expected_etag}"),
            format!("\"other\", {expected_etag}"),
            "*".into(),
        ] {
            let mut headers = HeaderMap::new();
            headers.insert(header::IF_NONE_MATCH, candidate.parse().unwrap());
            let not_modified = response(&headers, Some("image/png"), bytes.clone());
            assert_eq!(not_modified.status(), StatusCode::NOT_MODIFIED);
            assert_eq!(not_modified.headers()[header::ETAG], expected_etag.as_str());
            assert_eq!(
                not_modified.headers()[header::CACHE_CONTROL],
                IMMUTABLE_CACHE_CONTROL
            );
            assert_eq!(not_modified.headers()[header::VARY], AUTH_VARY);
        }

        let mut mismatch = HeaderMap::new();
        mismatch.insert(header::IF_NONE_MATCH, "\"0000\"".parse().unwrap());
        let fresh = response(&mismatch, Some("image/png"), bytes);
        assert_eq!(fresh.status(), StatusCode::OK);
    }
}
