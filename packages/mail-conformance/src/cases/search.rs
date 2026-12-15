//! Search profile conformance test cases.

use crate::cases::{find_by_msgid, CaseEnv};
use crate::driver::DriverError;
use crate::fixtures::{
    make_simple_eml, seed_baseline_core, MSG_EMPTY_PLAIN_RICH_HTML, MSG_PLAIN_1, MSG_QP_EDGE,
};
use crate::mailbox::ImapProfile;
use crate::protocol::{DriverCapabilities, MutationAction};
use crate::smtp_server::SmtpProfile;

/// Dispatch a search profile conformance case by ID.
pub(crate) async fn run(
    case_id: &str,
    caps: &DriverCapabilities,
    driver_cmd: &str,
) -> Option<Result<(), String>> {
    match case_id {
        "search.sender_and_subject_lexical" => Some(sender_and_subject_lexical(driver_cmd).await),
        "search.unread_and_boolean_filters" => {
            Some(unread_and_boolean_filters(caps, driver_cmd).await)
        }
        "search.body_text_and_unicode" => Some(body_text_and_unicode(driver_cmd).await),
        "search.qp_and_html_only_body" => Some(qp_and_html_only_body(driver_cmd).await),
        "search.attachment_filename_query" => Some(attachment_filename_query(driver_cmd).await),
        "search.email_address_punctuation" => Some(email_address_punctuation(driver_cmd).await),
        "search.imap_badcharset_graceful_fallback" => {
            Some(imap_badcharset_graceful_fallback(driver_cmd).await)
        }
        _ => None,
    }
}

async fn sender_and_subject_lexical(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        seed_baseline_core(&env.store);
        env.setup_default().await?;
        env.sync().await?;

        let budget_hits = env
            .driver
            .search("budget".to_string())
            .await
            .map_err(|e| format!("search 'budget' failed: {e}"))?;
        if budget_hits.len() != 1
            || find_by_msgid(&budget_hits, "<core-plain-1@conformance.test>").is_none()
        {
            return Err(format!(
                "search 'budget' expected exact 1 hit <core-plain-1@conformance.test>, got: {budget_hits:?}"
            ));
        }

        let sender_hits = env
            .driver
            .search("billing@vendor.example".to_string())
            .await
            .map_err(|e| format!("search 'billing@vendor.example' failed: {e}"))?;
        if find_by_msgid(&sender_hits, "<core-multi-1@conformance.test>").is_none() {
            return Err(format!(
                "search 'billing@vendor.example' missed <core-multi-1@conformance.test>: {sender_hits:?}"
            ));
        }
        if find_by_msgid(&sender_hits, "<core-plain-1@conformance.test>").is_some() {
            return Err(format!(
                "search 'billing@vendor.example' returned false positive <core-plain-1@conformance.test>: {sender_hits:?}"
            ));
        }

        let empty_hits = env
            .driver
            .search("zzz_no_such_token_999".to_string())
            .await
            .map_err(|e| format!("search 'zzz_no_such_token_999' failed: {e}"))?;
        if !empty_hits.is_empty() {
            return Err(format!(
                "search 'zzz_no_such_token_999' expected 0 hits, got: {empty_hits:?}"
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn unread_and_boolean_filters(
    caps: &DriverCapabilities,
    driver_cmd: &str,
) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        seed_baseline_core(&env.store);
        env.setup_default().await?;
        env.sync().await?;

        let unread_before = env
            .driver
            .search("is:unread".to_string())
            .await
            .map_err(|e| format!("search 'is:unread' failed: {e}"))?;
        let plain = find_by_msgid(&unread_before, "<core-plain-1@conformance.test>")
            .ok_or_else(|| {
                format!("search 'is:unread' missed <core-plain-1@conformance.test>: {unread_before:?}")
            })?;
        let plain_id = plain.id.clone();
        if unread_before.len() != 2
            || find_by_msgid(&unread_before, "<core-multi-1@conformance.test>").is_none()
            || find_by_msgid(&unread_before, "<core-utf8-1@conformance.test>").is_some()
        {
            return Err(format!(
                "search 'is:unread' expected exact set {{plain, multi}} excluding utf8, got: {unread_before:?}"
            ));
        }

        env.driver
            .mutate(plain_id, MutationAction::MarkRead)
            .await
            .map_err(|e| format!("MarkRead on plain failed: {e}"))?;
        env.sync().await?;

        let unread_after = env
            .driver
            .search("is:unread".to_string())
            .await
            .map_err(|e| format!("second search 'is:unread' failed: {e}"))?;
        if unread_after.len() != 1
            || find_by_msgid(&unread_after, "<core-multi-1@conformance.test>").is_none()
        {
            return Err(format!(
                "after MarkRead, 'is:unread' expected exact 1 hit <core-multi-1@conformance.test>, got: {unread_after:?}"
            ));
        }

        if caps.search_boolean {
            let or_hits = env
                .driver
                .search("budget OR invoice".to_string())
                .await
                .map_err(|e| format!("search 'budget OR invoice' failed: {e}"))?;
            if find_by_msgid(&or_hits, "<core-plain-1@conformance.test>").is_none()
                || find_by_msgid(&or_hits, "<core-multi-1@conformance.test>").is_none()
                || find_by_msgid(&or_hits, "<core-utf8-1@conformance.test>").is_some()
            {
                return Err(format!(
                    "search 'budget OR invoice' expected plain and multi without utf8, got: {or_hits:?}"
                ));
            }

            let not_hits = env
                .driver
                .search("invoice -budget".to_string())
                .await
                .map_err(|e| format!("search 'invoice -budget' failed: {e}"))?;
            if find_by_msgid(&not_hits, "<core-multi-1@conformance.test>").is_none()
                || find_by_msgid(&not_hits, "<core-plain-1@conformance.test>").is_some()
            {
                return Err(format!(
                    "search 'invoice -budget' expected multi without plain, got: {not_hits:?}"
                ));
            }
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn body_text_and_unicode(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        seed_baseline_core(&env.store);
        env.setup_default().await?;
        env.sync().await?;

        let unicode_hits = env
            .driver
            .search("Zürich".to_string())
            .await
            .map_err(|e| format!("search 'Zürich' failed: {e}"))?;
        if find_by_msgid(&unicode_hits, "<core-utf8-1@conformance.test>").is_none()
            || find_by_msgid(&unicode_hits, "<core-plain-1@conformance.test>").is_some()
            || find_by_msgid(&unicode_hits, "<core-multi-1@conformance.test>").is_some()
        {
            return Err(format!(
                "search 'Zürich' expected only <core-utf8-1@conformance.test>, got: {unicode_hits:?}"
            ));
        }

        let body_hits = env
            .driver
            .search("narwholtoken77".to_string())
            .await
            .map_err(|e| format!("search 'narwholtoken77' failed: {e}"))?;
        if find_by_msgid(&body_hits, "<core-utf8-1@conformance.test>").is_none()
            || find_by_msgid(&body_hits, "<core-plain-1@conformance.test>").is_some()
            || find_by_msgid(&body_hits, "<core-multi-1@conformance.test>").is_some()
        {
            return Err(format!(
                "search 'narwholtoken77' expected only <core-utf8-1@conformance.test>, got: {body_hits:?}"
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn qp_and_html_only_body(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        env.store.deliver(
            "INBOX",
            MSG_QP_EDGE.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 11:10:00 +0000",
        );
        env.store.deliver(
            "INBOX",
            MSG_EMPTY_PLAIN_RICH_HTML.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 11:45:00 +0000",
        );
        env.store.deliver(
            "INBOX",
            MSG_PLAIN_1.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:00:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let qp_hits = env
            .driver
            .search("foobar".to_string())
            .await
            .map_err(|e| format!("search 'foobar' failed: {e}"))?;
        if find_by_msgid(&qp_hits, "<torture-qp-1@conformance.test>").is_none() {
            return Err(format!(
                "search 'foobar' missed decoded QP message <torture-qp-1@conformance.test>: {qp_hits:?}"
            ));
        }
        if find_by_msgid(&qp_hits, "<core-plain-1@conformance.test>").is_some() {
            return Err(format!(
                "search 'foobar' returned false positive <core-plain-1@conformance.test>: {qp_hits:?}"
            ));
        }

        let html_hits = env
            .driver
            .search("VISIBLE_HTML_FALLBACK".to_string())
            .await
            .map_err(|e| format!("search 'VISIBLE_HTML_FALLBACK' failed: {e}"))?;
        if find_by_msgid(&html_hits, "<torture-empty-plain@conformance.test>").is_none() {
            return Err(format!(
                "search 'VISIBLE_HTML_FALLBACK' missed <torture-empty-plain@conformance.test>: {html_hits:?}"
            ));
        }
        if find_by_msgid(&html_hits, "<core-plain-1@conformance.test>").is_some() {
            return Err(format!(
                "search 'VISIBLE_HTML_FALLBACK' returned false positive <core-plain-1@conformance.test>: {html_hits:?}"
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn attachment_filename_query(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        seed_baseline_core(&env.store);
        env.setup_default().await?;
        env.sync().await?;

        let hits = env
            .driver
            .search("invoice-2026.pdf".to_string())
            .await
            .map_err(|e| format!("search 'invoice-2026.pdf' failed: {e}"))?;
        if find_by_msgid(&hits, "<core-multi-1@conformance.test>").is_none() {
            return Err(format!(
                "search 'invoice-2026.pdf' missed <core-multi-1@conformance.test>: {hits:?}"
            ));
        }
        if find_by_msgid(&hits, "<core-plain-1@conformance.test>").is_some() {
            return Err(format!(
                "search 'invoice-2026.pdf' returned false positive <core-plain-1@conformance.test>: {hits:?}"
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn email_address_punctuation(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        let plus_msg = make_simple_eml(
            "Alice Tag <alice.bob+tag@sub.example.com>",
            "Plus addressing test",
            "<search-plus-1@conformance.test>",
            "Tue, 15 Dec 2026 10:00:00 +0000",
            "",
            "Message from plus-addressed sender.",
        );
        env.store
            .deliver("INBOX", plus_msg, &[], "15-Dec-2026 10:00:00 +0000");
        env.store.deliver(
            "INBOX",
            MSG_PLAIN_1.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:00:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let hits = env
            .driver
            .search("alice.bob+tag@sub.example.com".to_string())
            .await
            .map_err(|e| format!("search 'alice.bob+tag@sub.example.com' failed: {e}"))?;
        if find_by_msgid(&hits, "<search-plus-1@conformance.test>").is_none() {
            return Err(format!(
                "search 'alice.bob+tag@sub.example.com' missed <search-plus-1@conformance.test>: {hits:?}"
            ));
        }
        if find_by_msgid(&hits, "<core-plain-1@conformance.test>").is_some() {
            return Err(format!(
                "search 'alice.bob+tag@sub.example.com' returned false positive <core-plain-1@conformance.test>: {hits:?}"
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn imap_badcharset_graceful_fallback(driver_cmd: &str) -> Result<(), String> {
    let imap_profile = ImapProfile {
        badcharset_utf8: true,
        ..ImapProfile::default()
    };
    let mut env = CaseEnv::start_custom(
        driver_cmd,
        imap_profile,
        SmtpProfile::default(),
        false,
        false,
        false,
        false,
    )
    .await?;
    let res: Result<(), String> = async {
        seed_baseline_core(&env.store);
        env.setup_default().await?;
        env.sync().await?;

        match env.driver.search("Zürich".to_string()).await {
            Ok(_) | Err(DriverError::Remote { .. }) => {}
            Err(e) => {
                return Err(format!(
                    "driver crashed or timed out on BADCHARSET UTF-8 search: {e}"
                ));
            }
        }

        let ascii_hits = env
            .driver
            .search("budget".to_string())
            .await
            .map_err(|e| format!("follow-up search 'budget' failed after BADCHARSET: {e}"))?;
        if find_by_msgid(&ascii_hits, "<core-plain-1@conformance.test>").is_none() {
            return Err(format!(
                "follow-up search 'budget' missed <core-plain-1@conformance.test>: {ascii_hits:?}"
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}
