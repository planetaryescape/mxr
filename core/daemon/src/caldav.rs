use reqwest::{Method, StatusCode};
use std::time::Duration;
use url::Url;

const TIMEOUT: Duration = Duration::from_secs(30);
pub const MAX_ICS_BYTES: usize = 1_000_000;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CalDavError {
    #[error("{0}")]
    InvalidUrl(String),
    #[error("CalDAV server rejected credentials: check your username and app-specific password")]
    Unauthorized,
    #[error("CalDAV calendar collection was not found at {0}")]
    NotFound(String),
    #[error("CalDAV endpoint at {0} did not advertise calendar-access support")]
    NotCalDav(String),
    #[error("CalDAV server already has a different version of this event; retry with force to overwrite")]
    Conflict,
    #[error("Calendar payload exceeds the 1 MB CalDAV limit")]
    TooLarge,
    #[error(
        "CalDAV server redirected to another address ({0}); check the calendar collection URL"
    )]
    Redirected(String),
    #[error("Could not reach {host}: {message}")]
    Http { host: String, message: String },
    #[error("CalDAV server answered {status}: {message}")]
    Server { status: u16, message: String },
}

pub fn normalize_collection_url(input: &str) -> Result<Url, CalDavError> {
    let mut url = Url::parse(input.trim())
        .map_err(|_| CalDavError::InvalidUrl(format!("\"{input}\" is not a valid URL")))?;
    let local = matches!(
        url.host_str(),
        Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
    );
    match url.scheme() {
        "https" => {}
        "http" if local => {}
        _ => {
            return Err(CalDavError::InvalidUrl(
                "CalDAV collection URL must start with https:// (http:// is allowed only for localhost)".into(),
            ));
        }
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err(CalDavError::InvalidUrl(format!("\"{input}\" has no host")));
    }
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url.set_query(None);
    url.set_fragment(None);
    if !url.path().ends_with('/') {
        let mut path = url.path().to_string();
        path.push('/');
        url.set_path(&path);
    }
    Ok(url)
}

pub fn sanitize_uid_segment(uid: &str) -> String {
    let mut out = String::new();
    for ch in uid.trim().chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '@') {
            out.push(ch);
        } else {
            out.push('_');
        }
        if out.len() >= 120 {
            break;
        }
    }
    let trimmed = out.trim_matches('.');
    if trimmed.is_empty() {
        "mxr-event".to_string()
    } else {
        trimmed.to_string()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalDavPutResult {
    pub href: String,
    pub etag: Option<String>,
    pub created: bool,
}

pub struct CalDavClient {
    collection_url: Url,
    username: String,
    password: String,
    http: reqwest::Client,
}

impl CalDavClient {
    pub fn new(collection_url: &str, username: &str, password: &str) -> Result<Self, CalDavError> {
        let collection_url = normalize_collection_url(collection_url)?;
        let username = username.trim().to_string();
        let password = password.trim().to_string();
        if username.is_empty() || password.is_empty() {
            return Err(CalDavError::Unauthorized);
        }
        let http = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("mxr/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|error| CalDavError::Http {
                host: collection_url.host_str().unwrap_or_default().to_string(),
                message: error.to_string(),
            })?;
        Ok(Self {
            collection_url,
            username,
            password,
            http,
        })
    }

    pub fn host(&self) -> String {
        self.collection_url
            .host_str()
            .unwrap_or_default()
            .to_string()
    }

    pub fn target_url(&self, uid: &str, existing_href: Option<&str>) -> Result<Url, CalDavError> {
        if let Some(href) = existing_href.map(str::trim).filter(|s| !s.is_empty()) {
            let resolved = self.collection_url.join(href).map_err(|_| {
                CalDavError::InvalidUrl(format!("Invalid stored CalDAV href: {href}"))
            })?;
            if resolved.scheme() != self.collection_url.scheme()
                || resolved.host_str() != self.collection_url.host_str()
                || resolved.port_or_known_default() != self.collection_url.port_or_known_default()
            {
                return Err(CalDavError::InvalidUrl(
                    "Stored CalDAV href points to a different origin than the configured calendar"
                        .into(),
                ));
            }
            return Ok(resolved);
        }
        let filename = format!("{}.ics", sanitize_uid_segment(uid));
        self.collection_url.join(&filename).map_err(|_| {
            CalDavError::InvalidUrl(format!("Could not build CalDAV event URL for {uid}"))
        })
    }

    pub async fn verify(&self) -> Result<(), CalDavError> {
        let resp = self
            .http
            .request(Method::OPTIONS, self.collection_url.clone())
            .basic_auth(&self.username, Some(&self.password))
            .send()
            .await
            .map_err(|e| self.http_error(e))?;

        let status = resp.status();
        if status.is_redirection() {
            let loc = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("unknown");
            return Err(CalDavError::Redirected(loc.to_string()));
        }
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            return Err(CalDavError::Unauthorized);
        }
        if status == StatusCode::NOT_FOUND {
            return Err(CalDavError::NotFound(self.collection_url.to_string()));
        }
        if status.is_success() {
            let dav = resp
                .headers()
                .get("dav")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if dav
                .split(',')
                .any(|part| part.trim().eq_ignore_ascii_case("calendar-access"))
            {
                return Ok(());
            }
        }
        if status == StatusCode::METHOD_NOT_ALLOWED || status.is_success() {
            let propfind = Method::from_bytes(b"PROPFIND").unwrap_or(Method::OPTIONS);
            let prop_resp = self
                .http
                .request(propfind, self.collection_url.clone())
                .basic_auth(&self.username, Some(&self.password))
                .header("Depth", "0")
                .header(reqwest::header::CONTENT_TYPE, "application/xml; charset=utf-8")
                .body(
                    r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/></d:prop></d:propfind>"#,
                )
                .send()
                .await
                .map_err(|e| self.http_error(e))?;
            let prop_status = prop_resp.status();
            if prop_status == StatusCode::UNAUTHORIZED || prop_status == StatusCode::FORBIDDEN {
                return Err(CalDavError::Unauthorized);
            }
            if prop_status == StatusCode::NOT_FOUND {
                return Err(CalDavError::NotFound(self.collection_url.to_string()));
            }
            if prop_status.is_success() || prop_status.as_u16() == 207 {
                let body = prop_resp.text().await.unwrap_or_default();
                if body.to_ascii_lowercase().contains("calendar") {
                    return Ok(());
                }
            }
            return Err(CalDavError::NotCalDav(self.collection_url.to_string()));
        }
        let body = resp.text().await.unwrap_or_default();
        Err(CalDavError::Server {
            status: status.as_u16(),
            message: body.chars().take(200).collect(),
        })
    }

    pub async fn put_event(
        &self,
        ics: &str,
        uid: &str,
        existing_href: Option<&str>,
        existing_etag: Option<&str>,
        force: bool,
    ) -> Result<CalDavPutResult, CalDavError> {
        if ics.len() > MAX_ICS_BYTES {
            return Err(CalDavError::TooLarge);
        }
        let url = self.target_url(uid, existing_href)?;
        let mut req = self
            .http
            .put(url.clone())
            .basic_auth(&self.username, Some(&self.password))
            .header(
                reqwest::header::CONTENT_TYPE,
                "text/calendar; charset=utf-8",
            );
        if !force {
            if let Some(etag) = existing_etag.map(str::trim).filter(|s| !s.is_empty()) {
                req = req.header(reqwest::header::IF_MATCH, etag);
            } else if existing_href.is_none() {
                req = req.header(reqwest::header::IF_NONE_MATCH, "*");
            }
        }
        let resp = req
            .body(ics.to_string())
            .send()
            .await
            .map_err(|e| self.http_error(e))?;
        let status = resp.status();
        if status.is_redirection() {
            let loc = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("unknown");
            return Err(CalDavError::Redirected(loc.to_string()));
        }
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            return Err(CalDavError::Unauthorized);
        }
        if status == StatusCode::PRECONDITION_FAILED {
            return Err(CalDavError::Conflict);
        }
        if status == StatusCode::NOT_FOUND {
            return Err(CalDavError::NotFound(url.to_string()));
        }
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(CalDavError::Server {
                status: status.as_u16(),
                message: body.chars().take(200).collect(),
            });
        }
        let mut etag = resp
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if etag.is_none() {
            if let Ok(head_resp) = self
                .http
                .head(url.clone())
                .basic_auth(&self.username, Some(&self.password))
                .send()
                .await
            {
                if head_resp.status().is_success() {
                    etag = head_resp
                        .headers()
                        .get(reqwest::header::ETAG)
                        .and_then(|v| v.to_str().ok())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                }
            }
        }
        Ok(CalDavPutResult {
            href: url.path().to_string(),
            etag,
            created: status == StatusCode::CREATED,
        })
    }

    pub async fn delete_event(
        &self,
        href: &str,
        etag: Option<&str>,
        force: bool,
    ) -> Result<(), CalDavError> {
        let url = self.target_url("", Some(href))?;
        let mut req = self
            .http
            .delete(url.clone())
            .basic_auth(&self.username, Some(&self.password));
        if !force {
            if let Some(etag) = etag.map(str::trim).filter(|s| !s.is_empty()) {
                req = req.header(reqwest::header::IF_MATCH, etag);
            }
        }
        let resp = req.send().await.map_err(|e| self.http_error(e))?;
        let status = resp.status();
        if status.is_redirection() {
            let loc = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("unknown");
            return Err(CalDavError::Redirected(loc.to_string()));
        }
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            return Err(CalDavError::Unauthorized);
        }
        if status == StatusCode::PRECONDITION_FAILED {
            return Err(CalDavError::Conflict);
        }
        if status == StatusCode::NOT_FOUND || status.is_success() {
            return Ok(());
        }
        let body = resp.text().await.unwrap_or_default();
        Err(CalDavError::Server {
            status: status.as_u16(),
            message: body.chars().take(200).collect(),
        })
    }

    fn http_error(&self, error: reqwest::Error) -> CalDavError {
        CalDavError::Http {
            host: self.host(),
            message: error.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn normalizes_collection_url_and_blocks_insecure_remote_http() {
        let url = normalize_collection_url("https://user:pass@caldav.example.com/dav/cal?a=1#frag")
            .unwrap();
        assert_eq!(url.as_str(), "https://caldav.example.com/dav/cal/");

        let local = normalize_collection_url("http://127.0.0.1:5232/user/default").unwrap();
        assert_eq!(local.as_str(), "http://127.0.0.1:5232/user/default/");

        assert!(matches!(
            normalize_collection_url("http://caldav.example.com/dav/cal"),
            Err(CalDavError::InvalidUrl(_))
        ));
    }

    #[test]
    fn rejects_cross_origin_stored_href() {
        let client = CalDavClient::new(
            "https://caldav.example.com/dav/user/default/",
            "alice",
            "secret",
        )
        .unwrap();
        assert!(matches!(
            client.target_url("uid-1", Some("https://evil.example/steal.ics")),
            Err(CalDavError::InvalidUrl(_))
        ));
        let same = client
            .target_url("uid-1", Some("/dav/user/default/uid-1.ics"))
            .unwrap();
        assert_eq!(
            same.as_str(),
            "https://caldav.example.com/dav/user/default/uid-1.ics"
        );
    }

    #[tokio::test]
    async fn verifies_puts_updates_handles_conflict_and_deletes_via_caldav() {
        let server = MockServer::start().await;
        Mock::given(method("OPTIONS"))
            .and(path("/calendars/me/"))
            .respond_with(ResponseTemplate::new(200).insert_header("DAV", "1, 2, calendar-access"))
            .mount(&server)
            .await;

        let client = CalDavClient::new(
            &format!("{}/calendars/me", server.uri()),
            "alice",
            "app-pass",
        )
        .unwrap();
        client.verify().await.unwrap();

        Mock::given(method("PUT"))
            .and(path("/calendars/me/evt-1@mxr.local.ics"))
            .and(header("if-none-match", "*"))
            .and(header("content-type", "text/calendar; charset=utf-8"))
            .respond_with(ResponseTemplate::new(201).insert_header("ETag", "\"etag-1\""))
            .mount(&server)
            .await;

        let created = client
            .put_event(
                "BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n",
                "evt-1@mxr.local",
                None,
                None,
                false,
            )
            .await
            .unwrap();
        assert!(created.created);
        assert_eq!(created.href, "/calendars/me/evt-1@mxr.local.ics");
        assert_eq!(created.etag.as_deref(), Some("\"etag-1\""));

        Mock::given(method("PUT"))
            .and(path("/calendars/me/evt-1@mxr.local.ics"))
            .and(header("if-match", "\"etag-1\""))
            .respond_with(ResponseTemplate::new(412))
            .mount(&server)
            .await;

        let conflict = client
            .put_event(
                "BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n",
                "evt-1@mxr.local",
                Some(&created.href),
                created.etag.as_deref(),
                false,
            )
            .await
            .unwrap_err();
        assert_eq!(conflict, CalDavError::Conflict);

        Mock::given(method("DELETE"))
            .and(path("/calendars/me/evt-1@mxr.local.ics"))
            .and(header("if-match", "\"etag-1\""))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;

        client
            .delete_event(&created.href, created.etag.as_deref(), false)
            .await
            .unwrap();
    }
}
