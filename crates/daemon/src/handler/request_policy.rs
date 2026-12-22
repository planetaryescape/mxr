use mxr_protocol::*;

pub(super) fn request_requires_send_capability(req: &Request) -> bool {
    matches!(classify_request(req), RequestClass::Send)
}

pub(super) fn request_requires_destructive_capability(req: &Request) -> bool {
    matches!(
        classify_request(req),
        RequestClass::Mutate | RequestClass::Destructive | RequestClass::Admin
    )
}

pub(super) fn request_is_draft_only(req: &Request) -> bool {
    matches!(classify_request(req), RequestClass::DraftOnly)
}

pub(super) fn request_is_read_only(req: &Request) -> bool {
    matches!(classify_request(req), RequestClass::Read)
}

pub(crate) fn request_is_abandonable(req: &Request) -> bool {
    request_is_read_only(req) && !matches!(req, Request::ExportRecords { .. })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starting_a_turn_or_generating_gists_requires_write_access() {
        for request in [
            Request::AssistantSend {
                conversation_id: None,
                message: "test".into(),
                context: Default::default(),
            },
            Request::AssistantDecide {
                conversation_id: "test".into(),
                decisions: Vec::new(),
            },
            Request::AssistantCancel {
                conversation_id: "test".into(),
            },
            Request::GetThreadGists {
                thread_ids: Vec::new(),
                generate: true,
                automated: false,
            },
        ] {
            assert!(!request_is_read_only(&request));
            assert!(!request_is_abandonable(&request));
            assert!(request_requires_destructive_capability(&request));
        }
        assert!(request_is_read_only(&Request::GetThreadGists {
            thread_ids: Vec::new(),
            generate: false,
            automated: false
        }));
    }

    #[test]
    fn account_removal_preview_requires_no_write_permission() {
        for dry_run in [true, false] {
            let request = Request::RemoveAccountConfig {
                key: "test".into(),
                purge_local_data: true,
                dry_run,
            };
            assert_eq!(request_is_read_only(&request), dry_run);
            assert_eq!(request_requires_destructive_capability(&request), !dry_run);
            assert_eq!(
                super::super::request_destructive_action(&request).is_none(),
                dry_run
            );
        }
    }
}
