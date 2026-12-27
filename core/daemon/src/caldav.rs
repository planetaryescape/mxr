use chrono::{DateTime, Utc};
use quick_xml::events::Event;
use reqwest::{Method, StatusCode};
use std::time::Duration;
use url::Url;

const TIMEOUT: Duration = Duration::from_secs(30);
pub const MAX_ICS_BYTES: usize = 1_000_000;
const MAX_REPORT_BYTES: usize = 10_000_000;
const MAX_ERROR_BYTES: usize = 4_096;
const MULTIGET_BATCH_SIZE: usize = 50;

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalDavRawResource {
    pub href: String,
    pub etag: Option<String>,
    pub calendar_data: String,
}

#[derive(Debug, Default)]
struct MultiStatusEntry {
    href: String,
    etag: Option<String>,
    calendar_data: Option<String>,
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

    pub async fn list_events(
        &self,
        start_utc: DateTime<Utc>,
        end_utc: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<CalDavRawResource>, CalDavError> {
        let cap = limit.clamp(1, 500);
        let start_str = start_utc.format("%Y%m%dT%H%M%SZ");
        let end_str = end_utc.format("%Y%m%dT%H%M%SZ");
        let query_body = format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<c:calendar-query xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:prop>
    <d:getetag/>
    <c:calendar-data/>
  </d:prop>
  <c:filter>
    <c:comp-filter name="VCALENDAR">
      <c:comp-filter name="VEVENT">
        <c:time-range start="{start_str}" end="{end_str}"/>
      </c:comp-filter>
    </c:comp-filter>
  </c:filter>
</c:calendar-query>"#
        );

        let report_xml = self.send_report(&query_body).await?;
        let entries = parse_multistatus(&report_xml)?;
        let collection_path = self.collection_url.path().trim_end_matches('/');

        let mut resources = Vec::new();
        let mut missing_hrefs = Vec::new();

        for entry in entries {
            let href = entry.href.trim().to_string();
            if href.is_empty()
                || href.ends_with('/')
                || href.trim_end_matches('/') == collection_path
            {
                continue;
            }
            if let Some(ics) = entry.calendar_data.filter(|data| !data.trim().is_empty()) {
                resources.push(CalDavRawResource {
                    href,
                    etag: entry.etag,
                    calendar_data: ics,
                });
            } else {
                missing_hrefs.push((href, entry.etag));
            }
            if resources.len() + missing_hrefs.len() >= cap {
                break;
            }
        }

        if !missing_hrefs.is_empty() {
            let remaining = cap.saturating_sub(resources.len());
            for chunk in missing_hrefs
                .into_iter()
                .take(remaining)
                .collect::<Vec<_>>()
                .chunks(MULTIGET_BATCH_SIZE)
            {
                let mut href_nodes = String::new();
                for (href, _) in chunk {
                    href_nodes.push_str("<d:href>");
                    href_nodes.push_str(&escape_xml(href));
                    href_nodes.push_str("</d:href>");
                }
                let multiget_body = format!(
                    r#"<?xml version="1.0" encoding="utf-8"?>
<c:calendar-multiget xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:prop>
    <d:getetag/>
    <c:calendar-data/>
  </d:prop>
  {href_nodes}
</c:calendar-multiget>"#
                );
                match self.send_report(&multiget_body).await {
                    Ok(mg_xml) => {
                        for item in parse_multistatus(&mg_xml)? {
                            let href = item.href.trim().to_string();
                            if href.is_empty() {
                                continue;
                            }
                            if let Some(ics) =
                                item.calendar_data.filter(|data| !data.trim().is_empty())
                            {
                                resources.push(CalDavRawResource {
                                    href,
                                    etag: item.etag,
                                    calendar_data: ics,
                                });
                            }
                        }
                    }
                    Err(CalDavError::Server {
                        status: 405 | 501, ..
                    }) => {
                        for (href, etag) in chunk {
                            if let Some(res) = self.get_event_raw(href, etag.clone()).await? {
                                resources.push(res);
                            }
                        }
                    }
                    Err(err) => return Err(err),
                }
            }
        }

        resources.truncate(cap);
        Ok(resources)
    }

    async fn send_report(&self, xml_body: &str) -> Result<String, CalDavError> {
        let report = Method::from_bytes(b"REPORT").unwrap_or(Method::POST);
        let resp = self
            .http
            .request(report, self.collection_url.clone())
            .basic_auth(&self.username, Some(&self.password))
            .header("Depth", "1")
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/xml; charset=utf-8",
            )
            .body(xml_body.to_string())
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
        if !(status.is_success() || status.as_u16() == 207) {
            let body = self
                .read_bounded_text(resp, MAX_ERROR_BYTES)
                .await
                .unwrap_or_default();
            return Err(CalDavError::Server {
                status: status.as_u16(),
                message: body.chars().take(200).collect(),
            });
        }
        let bytes = self.read_bounded_bytes(resp, MAX_REPORT_BYTES).await?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    async fn get_event_raw(
        &self,
        href: &str,
        fallback_etag: Option<String>,
    ) -> Result<Option<CalDavRawResource>, CalDavError> {
        let url = self.target_url("", Some(href))?;
        let resp = self
            .http
            .get(url)
            .basic_auth(&self.username, Some(&self.password))
            .send()
            .await
            .map_err(|e| self.http_error(e))?;
        let status = resp.status();
        if status == StatusCode::NOT_FOUND || status == StatusCode::GONE {
            return Ok(None);
        }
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
        if !status.is_success() {
            let body = self
                .read_bounded_text(resp, MAX_ERROR_BYTES)
                .await
                .unwrap_or_default();
            return Err(CalDavError::Server {
                status: status.as_u16(),
                message: body.chars().take(200).collect(),
            });
        }
        let etag = resp
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or(fallback_etag);
        let bytes = self.read_bounded_bytes(resp, MAX_ICS_BYTES).await?;
        let calendar_data = String::from_utf8_lossy(&bytes).into_owned();
        if calendar_data.trim().is_empty() {
            return Ok(None);
        }
        Ok(Some(CalDavRawResource {
            href: href.to_string(),
            etag,
            calendar_data,
        }))
    }

    async fn read_bounded_bytes(
        &self,
        mut resp: reqwest::Response,
        max_bytes: usize,
    ) -> Result<Vec<u8>, CalDavError> {
        if let Some(len) = resp.content_length() {
            if len > max_bytes as u64 {
                return Err(CalDavError::TooLarge);
            }
        }
        let mut out = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(|e| self.http_error(e))? {
            if out.len().saturating_add(chunk.len()) > max_bytes {
                return Err(CalDavError::TooLarge);
            }
            out.extend_from_slice(&chunk);
        }
        Ok(out)
    }

    async fn read_bounded_text(
        &self,
        mut resp: reqwest::Response,
        max_bytes: usize,
    ) -> Result<String, CalDavError> {
        let mut out = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(|e| self.http_error(e))? {
            let remaining = max_bytes.saturating_sub(out.len());
            if remaining == 0 {
                break;
            }
            let take = chunk.len().min(remaining);
            out.extend_from_slice(&chunk[..take]);
            if out.len() >= max_bytes {
                break;
            }
        }
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    fn http_error(&self, error: reqwest::Error) -> CalDavError {
        CalDavError::Http {
            host: self.host(),
            message: error.to_string(),
        }
    }
}

fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn decode_xml_entity(entity: &str) -> Option<String> {
    match entity {
        "amp" => Some("&".to_string()),
        "lt" => Some("<".to_string()),
        "gt" => Some(">".to_string()),
        "quot" => Some("\"".to_string()),
        "apos" => Some("'".to_string()),
        _ => {
            let stripped = entity.strip_prefix('#')?;
            let code = if let Some(hex) = stripped
                .strip_prefix('x')
                .or_else(|| stripped.strip_prefix('X'))
            {
                u32::from_str_radix(hex, 16).ok()?
            } else {
                stripped.parse::<u32>().ok()?
            };
            char::from_u32(code).map(|c| c.to_string())
        }
    }
}

fn parse_multistatus(xml: &str) -> Result<Vec<MultiStatusEntry>, CalDavError> {
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut entries = Vec::new();
    let mut current: Option<MultiStatusEntry> = None;
    let mut active_field: Option<&'static str> = None;

    loop {
        match reader.read_event() {
            Ok(Event::Start(tag)) => {
                let local = tag.local_name();
                let name = local.as_ref();
                if name.eq_ignore_ascii_case("response") {
                    current = Some(MultiStatusEntry::default());
                    active_field = None;
                } else if current.is_some() {
                    if name.eq_ignore_ascii_case("href") {
                        active_field = Some("href");
                    } else if name.eq_ignore_ascii_case("getetag") {
                        active_field = Some("getetag");
                    } else if name.eq_ignore_ascii_case("calendar-data") {
                        active_field = Some("calendar-data");
                    }
                }
            }
            Ok(Event::Text(text)) => {
                if let (Some(entry), Some(field)) = (current.as_mut(), active_field) {
                    let chunk = text.as_ref();
                    append_multistatus_chunk(entry, field, chunk);
                }
            }
            Ok(Event::CData(cdata)) => {
                if let (Some(entry), Some(field)) = (current.as_mut(), active_field) {
                    let chunk = cdata.as_ref();
                    append_multistatus_chunk(entry, field, chunk);
                }
            }
            Ok(Event::GeneralRef(entity)) => {
                if let (Some(entry), Some(field)) = (current.as_mut(), active_field) {
                    if let Some(decoded) = decode_xml_entity(entity.as_ref()) {
                        append_multistatus_chunk(entry, field, &decoded);
                    }
                }
            }
            Ok(Event::End(tag)) => {
                let local = tag.local_name();
                let name = local.as_ref();
                if name.eq_ignore_ascii_case("response") {
                    if let Some(mut entry) = current.take() {
                        entry.href = entry.href.trim().to_string();
                        if let Some(etag) = entry.etag.as_mut() {
                            let trimmed = etag.trim().to_string();
                            if trimmed.is_empty() {
                                entry.etag = None;
                            } else {
                                *etag = trimmed;
                            }
                        }
                        entries.push(entry);
                    }
                    active_field = None;
                } else if name.eq_ignore_ascii_case("href")
                    || name.eq_ignore_ascii_case("getetag")
                    || name.eq_ignore_ascii_case("calendar-data")
                {
                    active_field = None;
                }
            }
            Ok(Event::Eof) => break,
            Err(err) => {
                return Err(CalDavError::Server {
                    status: 207,
                    message: format!("invalid CalDAV XML response: {err}"),
                });
            }
            _ => {}
        }
    }
    Ok(entries)
}

fn append_multistatus_chunk(entry: &mut MultiStatusEntry, field: &str, chunk: &str) {
    match field {
        "href" => entry.href.push_str(chunk),
        "getetag" => entry.etag.get_or_insert_with(String::new).push_str(chunk),
        "calendar-data" => entry
            .calendar_data
            .get_or_insert_with(String::new)
            .push_str(chunk),
        _ => {}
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

    #[tokio::test]
    async fn lists_events_via_inline_report_and_multiget_fallback() {
        use wiremock::matchers::body_string_contains;

        let server = MockServer::start().await;
        let query_xml = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:response>
    <d:href>/calendars/me/</d:href>
    <d:propstat><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
  </d:response>
  <d:response>
    <d:href>/calendars/me/inline.ics</d:href>
    <d:propstat>
      <d:prop>
        <d:getetag>"e1"</d:getetag>
        <c:calendar-data>BEGIN:VCALENDAR
BEGIN:VEVENT
UID:inline-1
SUMMARY:Standup &amp; Sync
DTSTART:20261228T090000Z
DTEND:20261228T093000Z
END:VEVENT
END:VCALENDAR</c:calendar-data>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
  <d:response>
    <d:href>/calendars/me/zoho-only-href.ics</d:href>
    <d:propstat>
      <d:prop>
        <d:getetag>"e2"</d:getetag>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#;

        let multiget_xml = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:response>
    <d:href>/calendars/me/zoho-only-href.ics</d:href>
    <d:propstat>
      <d:prop>
        <d:getetag>"e2"</d:getetag>
        <c:calendar-data>BEGIN:VCALENDAR
BEGIN:VEVENT
UID:zoho-2
SUMMARY:Board Review
DTSTART:20261229T140000Z
DTEND:20261229T150000Z
END:VEVENT
END:VCALENDAR</c:calendar-data>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#;

        Mock::given(method("REPORT"))
            .and(path("/calendars/me/"))
            .and(body_string_contains("calendar-query"))
            .respond_with(ResponseTemplate::new(207).set_body_string(query_xml))
            .mount(&server)
            .await;

        Mock::given(method("REPORT"))
            .and(path("/calendars/me/"))
            .and(body_string_contains("calendar-multiget"))
            .and(body_string_contains("/calendars/me/zoho-only-href.ics"))
            .respond_with(ResponseTemplate::new(207).set_body_string(multiget_xml))
            .mount(&server)
            .await;

        let client = CalDavClient::new(
            &format!("{}/calendars/me/", server.uri()),
            "me@example.com",
            "secret",
        )
        .unwrap();
        let start = DateTime::parse_from_rfc3339("2026-12-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let end = DateTime::parse_from_rfc3339("2027-01-31T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let resources = client.list_events(start, end, 50).await.unwrap();
        assert_eq!(resources.len(), 2);
        assert_eq!(resources[0].href, "/calendars/me/inline.ics");
        assert!(resources[0]
            .calendar_data
            .contains("SUMMARY:Standup & Sync"));
        assert_eq!(resources[1].href, "/calendars/me/zoho-only-href.ics");
        assert!(resources[1].calendar_data.contains("SUMMARY:Board Review"));
    }

    #[test]
    fn parse_multistatus_rejects_malformed_xml() {
        let err = parse_multistatus("<d:multistatus><d:response><d:href>/a.ics</d:broken>")
            .expect_err("malformed XML must fail");
        assert!(matches!(err, CalDavError::Server { status: 207, .. }));
    }

    #[tokio::test]
    async fn list_events_propagates_get_fallback_errors() {
        let server = MockServer::start().await;
        let query_xml = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:">
  <d:response>
    <d:href>/calendars/me/fail.ics</d:href>
    <d:propstat><d:prop><d:getetag>"e1"</d:getetag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
  </d:response>
</d:multistatus>"#;

        Mock::given(method("REPORT"))
            .and(path("/calendars/me/"))
            .and(wiremock::matchers::body_string_contains("calendar-query"))
            .respond_with(ResponseTemplate::new(207).set_body_string(query_xml))
            .expect(1)
            .mount(&server)
            .await;

        Mock::given(method("REPORT"))
            .and(path("/calendars/me/"))
            .and(wiremock::matchers::body_string_contains(
                "calendar-multiget",
            ))
            .respond_with(ResponseTemplate::new(501))
            .expect(1)
            .mount(&server)
            .await;

        Mock::given(method("GET"))
            .and(path("/calendars/me/fail.ics"))
            .respond_with(ResponseTemplate::new(503).set_body_string("temporarily down"))
            .expect(1)
            .mount(&server)
            .await;

        let client =
            CalDavClient::new(&format!("{}/calendars/me/", server.uri()), "me", "pw").unwrap();
        let start = DateTime::from_timestamp(1_779_000_000, 0).unwrap();
        let end = DateTime::from_timestamp(1_782_000_000, 0).unwrap();
        let err = client
            .list_events(start, end, 50)
            .await
            .expect_err("503 on fallback GET must propagate");
        assert!(matches!(err, CalDavError::Server { status: 503, .. }));
    }
}
