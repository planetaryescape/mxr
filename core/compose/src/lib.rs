#![cfg_attr(
    test,
    expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )
)]

pub mod attachments;
pub mod body_regions;
pub mod draft_codec;
pub mod editor;
pub mod email;
pub mod forward;
pub mod frontmatter;
pub mod parse;
pub mod private_tmp;
pub mod render;

use crate::frontmatter::{ComposeError, ComposeFrontmatter};
pub use mxr_mail_parse::subject::{prefix_subject, strip_reply_forward_prefixes, SubjectMarker};
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub enum ComposeKind {
    New {
        to: String,
        subject: String,
    },
    Reply {
        reply_all: bool,
        in_reply_to: String,
        references: Vec<String>,
        thread_id: Option<String>,
        to: String,
        cc: String,
        subject: String,
        thread_context: String,
    },
    Forward {
        subject: String,
        /// Plain-text view of the original, including its forwarding headers.
        original_context: String,
        source: Option<mxr_core::ForwardSource>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposeSignature {
    pub name: String,
    pub body: String,
}

pub fn create_draft_file(kind: ComposeKind, from: &str) -> Result<(PathBuf, usize), ComposeError> {
    create_draft_file_with_signature(kind, from, None)
}

pub fn create_draft_file_with_signature(
    kind: ComposeKind,
    from: &str,
    signature: Option<&ComposeSignature>,
) -> Result<(PathBuf, usize), ComposeError> {
    let (path, cursor_line, content) = build_draft_file(kind, from, signature)?;
    private_tmp::write_private(&path, content.as_bytes())?;
    Ok((path, cursor_line))
}

/// Build the seed frontmatter for a compose kind without touching the filesystem.
/// Use this when the caller wants to skip $EDITOR (inline body, dry-run, etc.).
pub fn seed_frontmatter(kind: ComposeKind, from: &str) -> Result<ComposeFrontmatter, ComposeError> {
    seed_frontmatter_with_signature(kind, from, None)
}

pub fn seed_frontmatter_with_signature(
    kind: ComposeKind,
    from: &str,
    signature: Option<&ComposeSignature>,
) -> Result<ComposeFrontmatter, ComposeError> {
    let (frontmatter, _body) = seed_compose_with_signature(kind, from, signature)?;
    Ok(frontmatter)
}

pub fn seed_compose_with_signature(
    kind: ComposeKind,
    from: &str,
    signature: Option<&ComposeSignature>,
) -> Result<(ComposeFrontmatter, String), ComposeError> {
    let (_path, _cursor, content) = build_draft_file(kind, from, signature)?;
    frontmatter::parse_compose_file(&content)
}

pub async fn create_draft_file_async(
    kind: ComposeKind,
    from: &str,
) -> Result<(PathBuf, usize), ComposeError> {
    create_draft_file_async_with_signature(kind, from, None).await
}

pub async fn create_draft_file_async_with_signature(
    kind: ComposeKind,
    from: &str,
    signature: Option<&ComposeSignature>,
) -> Result<(PathBuf, usize), ComposeError> {
    let (path, cursor_line, content) = build_draft_file(kind, from, signature)?;
    private_tmp::write_private_async(&path, content.as_bytes()).await?;
    Ok((path, cursor_line))
}

pub fn read_draft_file(path: &Path) -> Result<String, ComposeError> {
    Ok(std::fs::read_to_string(path)?)
}

pub async fn read_draft_file_async(path: &Path) -> Result<String, ComposeError> {
    Ok(tokio::fs::read_to_string(path).await?)
}

pub fn write_draft_file(path: &Path, content: &str) -> Result<(), ComposeError> {
    Ok(std::fs::write(path, content)?)
}

pub async fn write_draft_file_async(path: &Path, content: &str) -> Result<(), ComposeError> {
    Ok(tokio::fs::write(path, content).await?)
}

pub fn delete_draft_file(path: &Path) -> Result<(), ComposeError> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

pub async fn delete_draft_file_async(path: &Path) -> Result<(), ComposeError> {
    match tokio::fs::remove_file(path).await {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn build_draft_file(
    kind: ComposeKind,
    from: &str,
    signature: Option<&ComposeSignature>,
) -> Result<(PathBuf, usize, String), ComposeError> {
    let draft_id = Uuid::now_v7();
    let path = private_tmp::private_scratch_dir()?.join(format!("mxr-draft-{draft_id}.md"));

    let (mut fm, mut body, context) = match kind {
        ComposeKind::New { to, subject } => {
            let fm = ComposeFrontmatter {
                to,
                subject,
                from: from.to_string(),
                ..Default::default()
            };
            (fm, String::new(), None)
        }
        ComposeKind::Reply {
            reply_all,
            in_reply_to,
            references,
            thread_id,
            to,
            cc,
            subject,
            thread_context,
        } => {
            let fm = ComposeFrontmatter {
                to,
                cc,
                subject: prefix_subject(SubjectMarker::Reply, &subject),
                from: from.to_string(),
                in_reply_to: Some(in_reply_to),
                intent: if reply_all {
                    mxr_core::DraftIntent::ReplyAll
                } else {
                    mxr_core::DraftIntent::Reply
                },
                references,
                thread_id,
                ..Default::default()
            };
            (fm, String::new(), Some(thread_context))
        }
        ComposeKind::Forward {
            subject,
            original_context,
            source,
        } => {
            let fm = ComposeFrontmatter {
                subject: prefix_subject(SubjectMarker::Forward, &subject),
                from: from.to_string(),
                intent: mxr_core::DraftIntent::Forward,
                attach: source
                    .as_ref()
                    .map_or_else(Vec::new, forward::resource_references),
                forward_source: source,
                ..Default::default()
            };
            let body = if original_context.starts_with(body_regions::FORWARD_HEADER) {
                format!("\n\n{original_context}")
            } else {
                format!("\n\n{}\n{original_context}", body_regions::FORWARD_HEADER)
            };
            (fm, body, None)
        }
    };

    if let Some(signature) = signature {
        fm.signature = Some(signature.name.clone());
        body = insert_signature_block(&body, &signature.body);
    }

    let content = frontmatter::render_compose_file(&fm, &body, context.as_deref())?;

    let cursor_line = content
        .lines()
        .enumerate()
        .skip(1)
        .find_map(|(i, line)| {
            if line == "---" {
                Some(i + 2) // line after ---, 1-indexed, +1 for blank line
            } else {
                None
            }
        })
        .unwrap_or(1);

    Ok((path, cursor_line, content))
}

pub fn append_signature_to_body(body: &str, signature_body: &str) -> String {
    let signature = signature_block(signature_body);
    if signature.is_empty() {
        return body.trim().to_string();
    }
    let body = body.trim();
    if body.is_empty() {
        signature
    } else {
        format!("{body}\n\n{signature}")
    }
}

fn insert_signature_block(body: &str, signature_body: &str) -> String {
    let signature = signature_block(signature_body);
    if signature.is_empty() {
        return body.to_string();
    }
    let body = body.trim();
    if body.is_empty() {
        signature
    } else if body.starts_with("---------- Forwarded message ----------") {
        format!("{signature}\n\n{body}")
    } else {
        format!("{body}\n\n{signature}")
    }
}

fn signature_block(signature_body: &str) -> String {
    let trimmed = signature_body.trim();
    if trimmed.is_empty() {
        String::new()
    } else if trimmed == "-- " || trimmed.starts_with("-- \n") {
        trimmed.to_string()
    } else {
        format!("-- \n{trimmed}")
    }
}

pub fn contains_header_control_chars(value: &str) -> bool {
    value.bytes().any(|b| matches!(b, b'\r' | b'\n' | b'\0'))
}

pub fn parse_strict_address_list(
    field: &str,
    raw: &str,
) -> Result<Vec<mxr_core::types::Address>, String> {
    if contains_header_control_chars(raw) {
        return Err(format!("{field} contains forbidden control characters"));
    }
    if raw.trim().is_empty() {
        return Ok(Vec::new());
    }
    let segments = split_strict_address_segments(field, raw)?;
    let mut addresses = Vec::new();
    for segment in segments {
        let trimmed = segment.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parsed = mxr_mail_parse::parse_address_list(trimmed);
        if parsed.len() != 1 {
            return Err(format!("Invalid {field} address: {trimmed}"));
        }
        for address in parsed {
            if !is_valid_strict_email(&address.email) {
                return Err(format!("Invalid {field} address: {trimmed}"));
            }
            if address
                .name
                .as_deref()
                .is_some_and(contains_header_control_chars)
            {
                return Err(format!("{field} contains forbidden control characters"));
            }
            addresses.push(address);
        }
    }
    if addresses.is_empty() {
        return Err(format!("Invalid {field} address: {}", raw.trim()));
    }
    Ok(addresses)
}

fn split_strict_address_segments<'a>(field: &str, raw: &'a str) -> Result<Vec<&'a str>, String> {
    let mut segments = Vec::new();
    let mut start = 0;
    let mut in_quotes = false;
    let mut in_domain_literal = false;
    let mut comment_depth: usize = 0;
    let mut escaped = false;

    for (idx, ch) in raw.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_quotes {
            match ch {
                '\\' => escaped = true,
                '"' => in_quotes = false,
                _ => {}
            }
            continue;
        }
        if in_domain_literal {
            match ch {
                '\\' => escaped = true,
                ']' => in_domain_literal = false,
                '[' => {
                    return Err(format!(
                        "Invalid {field} address: nested '[' in domain literal"
                    ));
                }
                _ => {}
            }
            continue;
        }
        if comment_depth > 0 {
            match ch {
                '\\' => escaped = true,
                '(' => comment_depth += 1,
                ')' => comment_depth -= 1,
                _ => {}
            }
            continue;
        }
        match ch {
            '"' => in_quotes = true,
            '[' => in_domain_literal = true,
            '(' => comment_depth += 1,
            ':' => {
                return Err(format!(
                    "Invalid {field} address: unquoted ':' is not allowed"
                ));
            }
            ',' => {
                segments.push(&raw[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }

    if in_quotes || in_domain_literal || comment_depth > 0 || escaped {
        return Err(format!(
            "Invalid {field} address: unclosed quote, bracket, or comment"
        ));
    }

    segments.push(&raw[start..]);
    Ok(segments)
}

fn is_valid_strict_email(email: &str) -> bool {
    if email.is_empty()
        || email
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
        || email.chars().any(char::is_whitespace)
    {
        return false;
    }
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };
    !local.is_empty() && !domain.is_empty() && !domain.contains('@')
}

pub fn validate_draft(frontmatter: &ComposeFrontmatter, body: &str) -> Vec<ComposeValidation> {
    validate_draft_with_mode(frontmatter, body, ComposeValidationMode::Send)
}

pub fn validate_draft_for_save(
    frontmatter: &ComposeFrontmatter,
    body: &str,
) -> Vec<ComposeValidation> {
    validate_draft_with_mode(frontmatter, body, ComposeValidationMode::SaveDraft)
}

fn validate_draft_with_mode(
    frontmatter: &ComposeFrontmatter,
    body: &str,
    mode: ComposeValidationMode,
) -> Vec<ComposeValidation> {
    let mut issues = Vec::new();

    if matches!(mode, ComposeValidationMode::Send) && frontmatter.to.trim().is_empty() {
        issues.push(ComposeValidation::MissingRecipients);
    }

    if contains_header_control_chars(&frontmatter.subject) {
        issues.push(ComposeValidation::Error(
            "Subject contains forbidden control characters".into(),
        ));
    }

    if frontmatter
        .in_reply_to
        .as_deref()
        .is_some_and(contains_header_control_chars)
    {
        issues.push(ComposeValidation::Error(
            "In-Reply-To contains forbidden control characters".into(),
        ));
    }

    if frontmatter
        .references
        .iter()
        .any(|reference| contains_header_control_chars(reference))
    {
        issues.push(ComposeValidation::Error(
            "References contains forbidden control characters".into(),
        ));
    }

    if frontmatter.subject.trim().is_empty() {
        issues.push(ComposeValidation::Warning("Subject is empty".into()));
    }

    if body.trim().is_empty() {
        issues.push(ComposeValidation::Warning("Message body is empty".into()));
    }
    if matches!(mode, ComposeValidationMode::Send) {
        let vars = unresolved_template_vars(body);
        if !vars.is_empty() {
            issues.push(ComposeValidation::Warning(format!(
                "Unresolved snippet variable(s): {}",
                vars.join(", ")
            )));
        }
    }

    for (field, raw) in [
        ("to", frontmatter.to.as_str()),
        ("cc", frontmatter.cc.as_str()),
        ("bcc", frontmatter.bcc.as_str()),
    ] {
        if let Err(error) = parse_strict_address_list(field, raw) {
            issues.push(ComposeValidation::Error(error));
        }
    }

    if contains_header_control_chars(&frontmatter.from) {
        issues.push(ComposeValidation::Error(
            "From contains forbidden control characters".into(),
        ));
    } else if !frontmatter.from.trim().is_empty() {
        match parse_strict_address_list("from", &frontmatter.from) {
            Ok(addresses) if addresses.len() <= 1 => {}
            Ok(_) | Err(_) => {
                issues.push(ComposeValidation::Error(format!(
                    "Invalid from address: {}",
                    frontmatter.from.trim()
                )));
            }
        }
    }

    issues
}

fn unresolved_template_vars(body: &str) -> Vec<String> {
    let mut vars = Vec::new();
    let mut rest = body;
    while let Some(start) = rest.find('{') {
        rest = &rest[start + 1..];
        let Some(end) = rest.find('}') else {
            break;
        };
        let name = rest[..end].trim();
        if !name.is_empty()
            && name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
            && !vars.iter().any(|existing| existing == name)
        {
            vars.push(name.to_string());
        }
        rest = &rest[end + 1..];
    }
    vars
}

#[derive(Debug)]
pub enum ComposeValidation {
    MissingRecipients,
    Error(String),
    Warning(String),
}

impl ComposeValidation {
    pub fn is_error(&self) -> bool {
        matches!(self, Self::MissingRecipients | Self::Error(_))
    }

    pub fn is_missing_recipients(&self) -> bool {
        matches!(self, Self::MissingRecipients)
    }
}

impl std::fmt::Display for ComposeValidation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingRecipients => {
                write!(f, "Error: Add at least one recipient")
            }
            Self::Error(msg) => write!(f, "Error: {msg}"),
            Self::Warning(msg) => write!(f, "Warning: {msg}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ComposeValidationMode {
    Send,
    SaveDraft,
}

#[cfg(test)]
mod tests {
    use super::*;
    use frontmatter::parse_compose_file;

    fn issue_messages(issues: &[ComposeValidation]) -> Vec<String> {
        issues.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn roundtrip_reply() {
        let (path, _) = create_draft_file(
            ComposeKind::Reply {
                reply_all: false,
                in_reply_to: "<msg-123@example.com>".into(),
                references: vec!["<root@example.com>".into(), "<msg-123@example.com>".into()],
                thread_id: None,
                to: "alice@example.com".into(),
                cc: "bob@example.com".into(),
                subject: "Deployment plan".into(),
                thread_context: "From: alice\nDate: 2026-03-15\n\nHey team?".into(),
            },
            "me@example.com",
        )
        .unwrap();
        let content = std::fs::read_to_string(&path).unwrap();
        let (fm, body) = parse_compose_file(&content).unwrap();
        assert_eq!(fm.subject, "Re: Deployment plan");
        assert_eq!(fm.to, "alice@example.com");
        assert!(fm.in_reply_to.is_some());
        assert_eq!(fm.intent, mxr_core::DraftIntent::Reply);
        assert_eq!(fm.references.len(), 2);
        assert!(!body.contains("Hey team?"));
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn creates_new_message_with_signature_block() {
        let signature = ComposeSignature {
            name: "Work".into(),
            body: "Alice".into(),
        };
        let (path, cursor) = create_draft_file_with_signature(
            ComposeKind::New {
                to: String::new(),
                subject: String::new(),
            },
            "me@example.com",
            Some(&signature),
        )
        .unwrap();

        let content = std::fs::read_to_string(&path).unwrap();
        let (fm, body) = parse_compose_file(&content).unwrap();

        assert_eq!(fm.signature.as_deref(), Some("Work"));
        assert_eq!(body, "-- \nAlice");
        assert!(cursor > 1);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn validates_rejects_unparseable_from() {
        let fm = ComposeFrontmatter {
            to: "alice@example.com".into(),
            subject: "Test".into(),
            from: "not-an-address".into(),
            ..Default::default()
        };
        let issues = validate_draft(&fm, "body");
        assert!(
            issues
                .iter()
                .any(|issue| issue.is_error() && issue.to_string().contains("not-an-address")),
            "a non-empty unparseable from must be a hard error: {:?}",
            issue_messages(&issues)
        );
        let ok = ComposeFrontmatter {
            to: "alice@example.com".into(),
            subject: "Test".into(),
            from: String::new(),
            ..Default::default()
        };
        assert!(validate_draft(&ok, "body")
            .iter()
            .all(|issue| !issue.to_string().contains("from address")));
    }

    #[test]
    fn validates_missing_recipient() {
        let fm = ComposeFrontmatter {
            to: String::new(),
            cc: String::new(),
            bcc: String::new(),
            subject: "Test".into(),
            from: "me@example.com".into(),
            in_reply_to: None,
            intent: mxr_core::DraftIntent::New,
            references: Vec::new(),
            thread_id: None,
            attach: Vec::new(),
            signature: None,
            forward_source: None,
        };
        let issues = validate_draft(&fm, "body");
        assert_eq!(
            issue_messages(&issues),
            vec!["Error: Add at least one recipient"]
        );
    }

    #[test]
    fn save_draft_allows_missing_recipient() {
        let fm = ComposeFrontmatter {
            to: String::new(),
            cc: String::new(),
            bcc: String::new(),
            subject: "Test".into(),
            from: "me@example.com".into(),
            in_reply_to: None,
            intent: mxr_core::DraftIntent::New,
            references: Vec::new(),
            thread_id: None,
            attach: Vec::new(),
            signature: None,
            forward_source: None,
        };
        let issues = validate_draft_for_save(&fm, "body");
        assert!(issues.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn create_draft_file_with_signature_uses_private_dir_and_0600_perms() {
        use std::os::unix::fs::PermissionsExt;

        let scratch = private_tmp::private_scratch_dir().expect("private scratch dir");
        let (path, _cursor) = create_draft_file_with_signature(
            ComposeKind::New {
                to: "alice@example.com".into(),
                subject: "Test".into(),
            },
            "me@example.com",
            None,
        )
        .unwrap();

        assert!(
            path.starts_with(&scratch),
            "draft path {path:?} should be inside private scratch dir {scratch:?}"
        );

        let meta = std::fs::metadata(&path).expect("metadata");
        let mode = meta.permissions().mode() & 0o777;
        assert_eq!(
            mode, 0o600,
            "draft file mode should be 0600, got {mode:04o}"
        );

        std::fs::remove_file(path).ok();
    }

    #[test]
    fn parse_strict_address_list_accepts_quoted_commas_and_multiple_recipients() {
        let quoted = parse_strict_address_list("to", "\"Doe, Jane\" <jane@example.org>").unwrap();
        assert_eq!(quoted.len(), 1);
        assert_eq!(quoted[0].name.as_deref(), Some("Doe, Jane"));
        assert_eq!(quoted[0].email, "jane@example.org");

        let multiple = parse_strict_address_list(
            "to",
            "\"Doe, Jane\" <jane@example.org>, bob@example.org, Carol <carol@example.org>",
        )
        .unwrap();
        assert_eq!(multiple.len(), 3);
        assert_eq!(multiple[0].email, "jane@example.org");
        assert_eq!(multiple[1].email, "bob@example.org");
        assert_eq!(multiple[2].email, "carol@example.org");
    }

    #[test]
    fn parse_strict_address_list_and_validate_draft_reject_header_injection_and_group_smuggling() {
        assert!(
            parse_strict_address_list("to", "alice@example.org\r\nBcc: attacker@evil.example")
                .is_err()
        );
        assert!(
            parse_strict_address_list("to", "alice@example.org\nBcc: attacker@evil.example")
                .is_err()
        );
        assert!(
            parse_strict_address_list("to", "alice@example.org Bcc: attacker@evil.example")
                .is_err()
        );

        let fm_to_inject = ComposeFrontmatter {
            to: "alice@example.org\r\nBcc: attacker@evil.example".into(),
            subject: "Hello".into(),
            from: "me@example.org".into(),
            ..Default::default()
        };
        assert!(validate_draft(&fm_to_inject, "body")
            .iter()
            .any(ComposeValidation::is_error));

        let fm_subject_inject = ComposeFrontmatter {
            to: "alice@example.org".into(),
            subject: "Hello\nBcc: attacker@evil.example".into(),
            from: "me@example.org".into(),
            ..Default::default()
        };
        assert!(validate_draft(&fm_subject_inject, "body")
            .iter()
            .any(ComposeValidation::is_error));

        let fm_group_smuggle = ComposeFrontmatter {
            to: "alice@example.org Bcc: attacker@evil.example".into(),
            subject: "Hello".into(),
            from: "me@example.org".into(),
            ..Default::default()
        };
        assert!(validate_draft(&fm_group_smuggle, "body")
            .iter()
            .any(ComposeValidation::is_error));

        let fm_quoted_comma = ComposeFrontmatter {
            to: "\"Doe, Jane\" <jane@example.org>".into(),
            subject: "Hello".into(),
            from: "me@example.org".into(),
            ..Default::default()
        };
        assert!(validate_draft(&fm_quoted_comma, "body")
            .iter()
            .all(|issue| !issue.is_error()));

        let ipv6 = parse_strict_address_list("to", "User <user@[IPv6:2001:db8::1]>").unwrap();
        assert_eq!(ipv6.len(), 1);
        assert_eq!(ipv6[0].email, "user@[IPv6:2001:db8::1]");
        assert!(parse_strict_address_list("to", "User <user@[IPv6:2001:db8::1>").is_err());
    }

    #[test]
    fn seed_compose_handles_reply_all_forward_and_signature_placement() {
        let reply_all = seed_frontmatter(
            ComposeKind::Reply {
                reply_all: true,
                in_reply_to: "<m1@example.com>".into(),
                references: vec!["<m1@example.com>".into()],
                thread_id: Some("thread-1".into()),
                to: "alice@example.com".into(),
                cc: "team@example.com".into(),
                subject: "Re: Plan".into(),
                thread_context: "Previous message".into(),
            },
            "me@example.com",
        )
        .expect("seed reply all");
        assert_eq!(reply_all.intent, mxr_core::DraftIntent::ReplyAll);
        assert_eq!(reply_all.subject, "Re: Plan");
        assert_eq!(reply_all.thread_id.as_deref(), Some("thread-1"));

        let sig = ComposeSignature {
            name: "Default".into(),
            body: "-- \nBob".into(),
        };
        let (fwd_fm, fwd_body) = seed_compose_with_signature(
            ComposeKind::Forward {
                subject: "Quarterly report".into(),
                original_context: "From: alice@example.com\n\nSee attached.".into(),
                source: None,
            },
            "me@example.com",
            Some(&sig),
        )
        .expect("seed forward");
        assert_eq!(fwd_fm.intent, mxr_core::DraftIntent::Forward);
        assert_eq!(fwd_fm.subject, "Fwd: Quarterly report");
        assert_eq!(fwd_fm.signature.as_deref(), Some("Default"));
        assert!(fwd_body.starts_with("-- \nBob\n\n---------- Forwarded message ----------"));

        let prefixed_header = format!("{}\nFrom: a@example.com", body_regions::FORWARD_HEADER);
        let (_, prefixed_body) = seed_compose_with_signature(
            ComposeKind::Forward {
                subject: "Already prefixed".into(),
                original_context: prefixed_header,
                source: None,
            },
            "me@example.com",
            None,
        )
        .expect("seed already-prefixed forward");
        assert_eq!(
            prefixed_body.matches(body_regions::FORWARD_HEADER).count(),
            1
        );

        let blank_sig = ComposeSignature {
            name: "Blank".into(),
            body: "   ".into(),
        };
        let fm_blank = seed_frontmatter_with_signature(
            ComposeKind::New {
                to: "alice@example.com".into(),
                subject: "Hello".into(),
            },
            "me@example.com",
            Some(&blank_sig),
        )
        .expect("seed blank signature");
        assert_eq!(fm_blank.signature.as_deref(), Some("Blank"));
    }

    #[tokio::test]
    async fn draft_file_sync_and_async_lifecycle_roundtrips_and_deletes_idempotently() {
        let (path, cursor) = create_draft_file_async(
            ComposeKind::New {
                to: "alice@example.com".into(),
                subject: "Async draft".into(),
            },
            "me@example.com",
        )
        .await
        .expect("create async draft");
        assert!(cursor > 1);

        let initial = read_draft_file(&path).expect("read sync");
        assert!(initial.contains("subject: Async draft"));

        write_draft_file(&path, "updated sync").expect("write sync");
        assert_eq!(
            read_draft_file_async(&path).await.expect("read async"),
            "updated sync"
        );

        write_draft_file_async(&path, "updated async")
            .await
            .expect("write async");
        assert_eq!(
            read_draft_file(&path).expect("read updated"),
            "updated async"
        );

        delete_draft_file(&path).expect("delete sync");
        delete_draft_file(&path).expect("delete missing sync is idempotent");
        delete_draft_file_async(&path)
            .await
            .expect("delete missing async is idempotent");
        assert!(read_draft_file(&path).is_err());

        let (path2, _) = create_draft_file_async(
            ComposeKind::New {
                to: "bob@example.com".into(),
                subject: "Second".into(),
            },
            "me@example.com",
        )
        .await
        .expect("create second async draft");
        delete_draft_file_async(&path2)
            .await
            .expect("delete existing async");
        assert!(!path2.exists());
    }

    #[test]
    fn append_signature_to_body_handles_empty_body_empty_signature_and_existing_delimiter() {
        assert_eq!(append_signature_to_body("  Hello  ", "   "), "Hello");
        assert_eq!(append_signature_to_body("   ", "Alice"), "-- \nAlice");
        assert_eq!(
            append_signature_to_body("Hello", "Alice"),
            "Hello\n\n-- \nAlice"
        );
        assert_eq!(
            append_signature_to_body("Hello", "-- \nAlice"),
            "Hello\n\n-- \nAlice"
        );
        assert_eq!(
            insert_signature_block("Draft body", "Alice"),
            "Draft body\n\n-- \nAlice"
        );
    }

    #[test]
    fn parse_strict_address_list_handles_comments_escapes_and_invalid_syntax() {
        let empty = parse_strict_address_list("cc", "   ").expect("blank list is empty");
        assert!(empty.is_empty());

        let escaped = parse_strict_address_list(
            "to",
            "\"Alice \\\"A\\\" Smith\" <alice@example.com>, bob@example.com (outer (inner \\) note))",
        )
        .expect("escaped quotes and nested comments parse");
        assert_eq!(escaped.len(), 2);
        assert_eq!(escaped[0].email, "alice@example.com");
        assert_eq!(escaped[1].email, "bob@example.com");

        let domain_escaped =
            parse_strict_address_list("to", "user@[192\\.0\\.2\\.1]").expect("escaped domain");
        assert_eq!(domain_escaped.len(), 1);

        for invalid in [
            ", ,",
            "\"Unclosed <a@example.com>",
            "a@example.com (unclosed",
            "user@[192.[0].2.1]",
            "\"trailing\\",
            "@example.com",
            "alice@",
            "alice@a@b.com",
        ] {
            let err = parse_strict_address_list("to", invalid)
                .expect_err("invalid address syntax must be rejected");
            assert!(err.contains("Invalid to address"), "got {err}");
        }
    }

    #[test]
    fn validate_draft_reports_control_chars_multiple_from_and_unresolved_template_vars() {
        let fm = ComposeFrontmatter {
            to: "alice@example.com".into(),
            subject: String::new(),
            from: "a@example.com, b@example.com".into(),
            in_reply_to: Some("<id\r\n@example.com>".into()),
            references: vec!["<ref\0@example.com>".into()],
            ..Default::default()
        };
        let issues = validate_draft(
            &fm,
            "Hi {first_name}, see {first_name} and {project-id} {open",
        );
        let messages = issue_messages(&issues);
        assert!(messages
            .iter()
            .any(|m| m == "Error: In-Reply-To contains forbidden control characters"));
        assert!(messages
            .iter()
            .any(|m| m == "Error: References contains forbidden control characters"));
        assert!(messages.iter().any(|m| m == "Warning: Subject is empty"));
        assert!(messages
            .iter()
            .any(|m| m == "Warning: Unresolved snippet variable(s): first_name, project-id"));
        assert!(messages
            .iter()
            .any(|m| m == "Error: Invalid from address: a@example.com, b@example.com"));

        let save_issues = validate_draft_for_save(&fm, "Hi {first_name}");
        assert!(issue_messages(&save_issues)
            .iter()
            .all(|m| !m.contains("Unresolved snippet")));

        let fm_from_ctrl = ComposeFrontmatter {
            to: String::new(),
            subject: "Hi".into(),
            from: "me@example.com\nX-Bad: 1".into(),
            ..Default::default()
        };
        let ctrl_issues = validate_draft(&fm_from_ctrl, "");
        assert!(ctrl_issues
            .iter()
            .any(ComposeValidation::is_missing_recipients));
        assert!(issue_messages(&ctrl_issues)
            .iter()
            .any(|m| m == "Error: From contains forbidden control characters"));
        assert!(issue_messages(&ctrl_issues)
            .iter()
            .any(|m| m == "Warning: Message body is empty"));
    }
}
