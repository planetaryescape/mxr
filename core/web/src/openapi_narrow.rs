use std::collections::BTreeMap;
use utoipa::openapi::schema::{OneOfBuilder, Schema};
use utoipa::openapi::{OpenApi, Ref, RefOr};
use utoipa::Modify;

pub(crate) struct NarrowResponseDataVariants;

impl Modify for NarrowResponseDataVariants {
    fn modify(&self, openapi: &mut OpenApi) {
        let Some(components) = openapi.components.as_mut() else {
            return;
        };
        let Some(RefOr::T(Schema::OneOf(response_data))) =
            components.schemas.get_mut("ResponseData")
        else {
            return;
        };

        let mut variant_index: BTreeMap<String, usize> = BTreeMap::new();
        for (idx, item) in response_data.items.iter().enumerate() {
            if let Some(kind) = extract_kind_enum(item) {
                variant_index.insert(kind, idx);
            }
        }

        let mut promoted: BTreeMap<String, (String, RefOr<Schema>)> = BTreeMap::new();
        let mut rewrites: Vec<(String, &'static [&'static str])> = Vec::new();

        for item in openapi.paths.paths.values() {
            for op in [
                item.get.as_ref(),
                item.post.as_ref(),
                item.put.as_ref(),
                item.patch.as_ref(),
                item.delete.as_ref(),
            ]
            .into_iter()
            .flatten()
            {
                if !returns_generic_response_data(op) {
                    continue;
                }
                let Some(op_id) = op.operation_id.as_deref() else {
                    continue;
                };
                let Some(variants) = response_variants_for(op_id) else {
                    continue;
                };
                if variants.iter().any(|v| !variant_index.contains_key(*v)) {
                    continue;
                }
                for &variant in variants {
                    if !promoted.contains_key(variant) {
                        if let Some(&idx) = variant_index.get(variant) {
                            let schema_name = format!("BridgeReply{variant}");
                            let variant_schema = std::mem::replace(
                                &mut response_data.items[idx],
                                RefOr::Ref(Ref::from_schema_name(schema_name.clone())),
                            );
                            promoted.insert(variant.to_string(), (schema_name, variant_schema));
                        }
                    }
                }
                rewrites.push((op_id.to_string(), variants));
            }
        }

        for (_, (schema_name, schema)) in promoted {
            components.schemas.insert(schema_name, schema);
        }

        let rewrite_map: BTreeMap<String, &'static [&'static str]> = rewrites.into_iter().collect();

        for item in openapi.paths.paths.values_mut() {
            for op in [
                item.get.as_mut(),
                item.post.as_mut(),
                item.put.as_mut(),
                item.patch.as_mut(),
                item.delete.as_mut(),
            ]
            .into_iter()
            .flatten()
            {
                let Some(op_id) = op.operation_id.as_deref() else {
                    continue;
                };
                let Some(&variants) = rewrite_map.get(op_id) else {
                    continue;
                };
                let Some(RefOr::T(response)) = op.responses.responses.get_mut("200") else {
                    continue;
                };
                let Some(RefOr::T(content)) = response.content.get_mut("application/json") else {
                    continue;
                };
                let target_schema = if variants.len() == 1 {
                    RefOr::Ref(Ref::from_schema_name(format!("BridgeReply{}", variants[0])))
                } else {
                    let mut one_of = OneOfBuilder::new();
                    for variant in variants {
                        one_of = one_of.item(RefOr::Ref(Ref::from_schema_name(format!(
                            "BridgeReply{variant}"
                        ))));
                    }
                    RefOr::T(Schema::OneOf(one_of.build()))
                };
                content.schema = Some(target_schema);
            }
        }
    }
}

fn extract_kind_enum(item: &RefOr<Schema>) -> Option<String> {
    let RefOr::T(Schema::Object(obj)) = item else {
        return None;
    };
    let RefOr::T(Schema::Object(kind_prop)) = obj.properties.get("kind")? else {
        return None;
    };
    let values = kind_prop.enum_values.as_ref()?;
    values.first()?.as_str().map(ToString::to_string)
}

fn returns_generic_response_data(op: &utoipa::openapi::path::Operation) -> bool {
    let Some(RefOr::T(response)) = op.responses.responses.get("200") else {
        return false;
    };
    let Some(RefOr::T(content)) = response.content.get("application/json") else {
        return false;
    };
    let Some(RefOr::Ref(reference)) = content.schema.as_ref() else {
        return false;
    };
    reference.ref_location == "#/components/schemas/ResponseData"
}

fn response_variants_for(op_id: &str) -> Option<&'static [&'static str]> {
    match op_id {
        "account_addresses_add" => Some(&["AccountAddressChanged"]),
        "account_addresses_list" => Some(&["AccountAddresses"]),
        "account_addresses_primary" => Some(&["AccountAddressChanged"]),
        "account_addresses_remove" => Some(&["AccountAddressChanged"]),
        "account_disable" => Some(&["AccountOperation"]),
        "account_identity" => Some(&["AccountOperation"]),
        "account_remove" => Some(&["AccountOperation"]),
        "accounts_config" => Some(&["AccountsConfig"]),
        "admin_activity_count" => Some(&["ActivityCount"]),
        "admin_activity_export" => Some(&["ActivityExportResult"]),
        "admin_activity_list" => Some(&["ActivityEntries"]),
        "admin_activity_pause" => Some(&["Acknowledged"]),
        "admin_activity_prune" => Some(&["ActivityAffected"]),
        "admin_activity_redact" => Some(&["ActivityAffected"]),
        "admin_activity_resume" => Some(&["Acknowledged"]),
        "admin_activity_saved_delete" => Some(&["ActivityAffected"]),
        "admin_activity_saved_get" => Some(&["SavedActivityFilterDetail"]),
        "admin_activity_saved_list" => Some(&["SavedActivityFilters"]),
        "admin_activity_saved_upsert" => Some(&["Acknowledged"]),
        "admin_activity_stats" => Some(&["ActivityStatBuckets"]),
        "admin_events" => Some(&["EventLogEntries"]),
        "admin_events_categories" => Some(&["EventCategories"]),
        "admin_events_count" => Some(&["EventLogCount"]),
        "admin_logs" => Some(&["LogLines"]),
        "analytics_cadence_drift" => Some(&["CadenceDriftList"]),
        "analytics_contact_asymmetry" => Some(&["ContactAsymmetry"]),
        "analytics_contact_decay" => Some(&["ContactDecay"]),
        "analytics_largest_messages" => Some(&["LargestMessages"]),
        "analytics_rebuild" => Some(&["AnalyticsRebuildSummary"]),
        "analytics_refresh_contacts" => Some(&["RefreshedContacts"]),
        "analytics_response_time" => Some(&["ResponseTime"]),
        "analytics_stale_threads" => Some(&["StaleThreads"]),
        "analytics_storage_breakdown" => Some(&["StorageBreakdown"]),
        "analytics_wrapped" => Some(&["Wrapped"]),
        "archive_preview" => Some(&["ArchiveOperation"]),
        "archive_query" => Some(&["ArchiveOperation"]),
        "archive_submit" => Some(&["ArchiveOperation"]),
        "archive_workspace" => Some(&["ArchiveWorkspace"]),
        "cadence_watch_list" => Some(&["CadenceWatchList"]),
        "compose_session_promises" => Some(&["Promises"]),
        "mail_archive_ask" => Some(&["ArchiveAnswer"]),
        "mail_arrivals" => Some(&["Arrivals"]),
        "mail_arrivals_list" => Some(&["ArrivalList"]),
        "mail_arrivals_modes" => Some(&["ArrivalModes"]),
        "mail_assistant_auto_approve" => Some(&["AssistantConversation"]),
        "mail_assistant_availability" => Some(&["AssistantAvailability"]),
        "mail_assistant_cancel" => Some(&["AssistantConversation"]),
        "mail_assistant_decide" => Some(&["AssistantConversation"]),
        "mail_assistant_delete" => Some(&["AssistantDelete"]),
        "mail_assistant_get" => Some(&["AssistantConversation"]),
        "mail_assistant_list" => Some(&["AssistantConversations"]),
        "mail_assistant_models" => Some(&["AssistantModels"]),
        "mail_assistant_send" => Some(&["AssistantConversation"]),
        "mail_assistant_set_model" => Some(&["AssistantModelChange"]),
        "mail_assistant_step_rows" => Some(&["AssistantStepRows"]),
        "mail_classify_report" => Some(&["ClassifyReport"]),
        "mail_codes" => Some(&["OneTimeCodes"]),
        "mail_commitments_list" => Some(&["CommitmentList"]),
        "mail_commitments_record" => Some(&["RecordedPromise"]),
        "mail_commitments_resolve" => Some(&["Ack"]),
        "mail_commitments_reopen" => Some(&["Ack"]),
        "mail_contacts_briefing" => Some(&["RecipientBriefing"]),
        "mail_contacts_expert" => Some(&["ExpertSuggestions"]),
        "mail_corrections" => Some(&["Corrections"]),
        "mail_count" => Some(&["Count"]),
        "mail_desk" => Some(&["Desk"]),
        "mail_desk_dismiss" => Some(&["DeskThreadsDismissed"]),
        "mail_desk_done" => Some(&["DeskItemsResolved"]),
        "mail_desk_later" => Some(&["ThreadsDeferred"]),
        "mail_desk_restore" => Some(&["DeskThreadsRestored"]),
        "mail_draft_compose" => Some(&["DraftSuggestion"]),
        "mail_draft_refine" => Some(&["DraftSuggestion"]),
        "mail_draft_resolve_conflict" => Some(&["Draft", "Ack"]),
        "mail_draft_retry_sync" => Some(&["DraftSyncStatus"]),
        "mail_draft_sync_status" => Some(&["DraftSyncStatus"]),
        "mail_drafts_delete_stored" => Some(&["Ack"]),
        "mail_drafts_orphaned_list" => Some(&["Drafts"]),
        "mail_drafts_reset_orphan" => Some(&["Ack"]),
        "mail_drafts_save_local" => Some(&["Draft"]),
        "mail_drafts_send_stored" => Some(&["SendReceipt", "SendOutcome"]),
        "mail_drafts_sync_status_list" => Some(&["DraftSyncStatuses"]),
        "mail_export_search" => Some(&["ExportResult"]),
        "mail_freshness" => Some(&["Freshness"]),
        "mail_hint_seen" => Some(&["ModeGuides", "HintSeen"]),
        "mail_humanizer_rewrite" => Some(&["HumanizedText"]),
        "mail_humanizer_score" => Some(&["HumanizerReport"]),
        "mail_job_detail" => Some(&["Job"]),
        "mail_jobs" => Some(&["Jobs"]),
        "mail_message_body" => Some(&["Body"]),
        "mail_message_html_images" => Some(&["HtmlImageAssets"]),
        "mail_message_kind" => Some(&["MessageKind"]),
        "mail_message_move" => Some(&["MessageMoved"]),
        "mail_message_raw_headers" => Some(&["Headers"]),
        "mail_message_set_flags" => Some(&["Ack"]),
        "mail_messages_pin" => Some(&["MessagesPinned"]),
        "mail_microsoft_todo_link" => Some(&["MicrosoftTodoSend"]),
        "mail_microsoft_todo_status" => Some(&["MicrosoftTodoStatus"]),
        "mail_microsoft_todo_sync" => Some(&["MicrosoftTodoSync"]),
        "mail_mode_done" => Some(&["ModeDone"]),
        "mail_mode_guide" => Some(&["ModeGuides"]),
        "mail_mode_membership_get" => Some(&["ModeMembership"]),
        "mail_mode_membership_post" => Some(&["ModeMembership"]),
        "mail_move_undo" => Some(&["MoveUndone"]),
        "mail_now" => Some(&["Now"]),
        "mail_now_breakthroughs_dismiss" => Some(&["Ack"]),
        "mail_owed" => Some(&["OwedReplies"]),
        "mail_people" => Some(&["Messages"]),
        "mail_people_ack" => Some(&["MessagesAck"]),
        "mail_people_merge" => Some(&["PersonMerge"]),
        "mail_people_merge_suggestions" => Some(&["MergeSuggestions"]),
        "mail_people_page" => Some(&["PersonPage"]),
        "mail_people_split" => Some(&["PersonMerge"]),
        "mail_place_list" => Some(&["Place"]),
        "mail_place_sweep" => Some(&["PlaceSwept"]),
        "mail_rail" => Some(&["Rail"]),
        "mail_reading_article" => Some(&["ReadingArticle"]),
        "mail_reading_edition" => Some(&["ReadingEdition"]),
        "mail_reading_engagement" => Some(&["ReadingEngagement"]),
        "mail_reading_highlight_note" => Some(&["ReadingHighlightChanged"]),
        "mail_reading_highlight_remove" => Some(&["ReadingHighlightChanged"]),
        "mail_reading_highlights_get" => Some(&["ReadingHighlights"]),
        "mail_reading_highlights_post" => Some(&["ReadingHighlight"]),
        "mail_reading_item" => Some(&["ReadingItem"]),
        "mail_reading_later" => Some(&["ReadingLater"]),
        "mail_reading_marginalia_get" => Some(&["MarginaliaStatus"]),
        "mail_reading_marginalia_post" => Some(&["MarginaliaStatus"]),
        "mail_reading_marginalia_send" => Some(&["MarginaliaSend"]),
        "mail_reading_marginalia_sync" => Some(&["MarginaliaSync"]),
        "mail_reading_sources" => Some(&["ReadingSource"]),
        "mail_record_field" => Some(&["RecordChange"]),
        "mail_record_get" => Some(&["Record"]),
        "mail_records_answer" => Some(&["RecordAnswer"]),
        "mail_records_dismiss" => Some(&["RecordChange"]),
        "mail_records_export" => Some(&["RecordExport"]),
        "mail_records_file" => Some(&["RecordChange"]),
        "mail_records_ledger" => Some(&["RecordLedger"]),
        "mail_records_sender" => Some(&["RecordChange"]),
        "mail_records_subscriptions" => Some(&["RecordSubscriptions"]),
        "mail_recover_send_outcome" => Some(&["SendRecoveryPreview", "SendReceipt", "SendOutcome"]),
        "mail_relationship_profile" => Some(&["RelationshipProfile"]),
        "mail_relationship_rebuild" => Some(&["RelationshipProfile"]),
        "mail_row_seen" => Some(&["Ack"]),
        "mail_send_outcome" => Some(&["SendOutcome"]),
        "mail_send_time" => Some(&["SendTimeRecommendationResponse"]),
        "mail_sender_kind" => Some(&["SenderKindSet"]),
        "mail_signature_default_clear" => Some(&["Ack"]),
        "mail_signature_default_set" => Some(&["SignatureData"]),
        "mail_signature_defaults_list" => Some(&["SignatureDefaults"]),
        "mail_signature_resolve" => Some(&["ResolvedSignature"]),
        "mail_signatures_delete" => Some(&["Ack"]),
        "mail_signatures_list" => Some(&["Signatures"]),
        "mail_signatures_upsert" => Some(&["SignatureData"]),
        "mail_sync_status" => Some(&["SyncStatus"]),
        "mail_thread_briefing" => Some(&["ThreadBriefing"]),
        "mail_thread_context" => Some(&["ThreadContext"]),
        "mail_thread_gist" => Some(&["ThreadGist"]),
        "mail_thread_gists" => Some(&["ThreadGists"]),
        "mail_thread_previews" => Some(&["ThreadPreviews"]),
        "mail_time_resolve" => Some(&["ResolvedTime"]),
        "mail_todo_correct" => Some(&["TodoChange"]),
        "mail_todo_edit" => Some(&["TodoChange"]),
        "mail_todo_get" => Some(&["Todo"]),
        "mail_todo_payment_details" => Some(&["TodoPaymentDetails"]),
        "mail_todo_resolve" => Some(&["TodoChange"]),
        "mail_todo_schedule" => Some(&["TodoChange"]),
        "mail_todo_undo_correction" => Some(&["TodoChange"]),
        "mail_todos_catchup_get" => Some(&["TodoCatchup"]),
        "mail_todos_catchup_set" => Some(&["TodoChange"]),
        "mail_todos_create" => Some(&["TodoChange"]),
        "mail_todos_in_state" => Some(&["Todos"]),
        "mail_todos_runway" => Some(&["TodoRunway"]),
        "mail_todos_state" => Some(&["TodoChange"]),
        "mail_unsnooze_one" => Some(&["Ack"]),
        "mail_updates_digest" => Some(&["UpdatesDigest"]),
        "mail_updates_let_go" => Some(&["UpdatesLetGo"]),
        "mail_updates_source" => Some(&["UpdateSource"]),
        "mail_whois" => Some(&["EntityExplanation"]),
        "mutation_undo" => Some(&["MutationResult", "Ack"]),
        "notification_chimes_get" => Some(&["NotificationChimes"]),
        "notification_chimes_update" => Some(&["NotificationChimes"]),
        "platform_accounts_authorize" => Some(&["AccountOperation"]),
        "platform_accounts_repair" => Some(&["AccountOperation"]),
        "platform_keymap_get" => Some(&["Keymap"]),
        "platform_keymap_update" => Some(&["KeysUpdate"]),
        "platform_voice_get" => Some(&["UserVoice"]),
        "platform_voice_rebuild" => Some(&["UserVoice"]),
        "recovery_activate" => Some(&["RecoveryAction"]),
        "recovery_prepare" => Some(&["RecoveryAction"]),
        "recovery_status" => Some(&["RecoveryStatus"]),
        "reminders_cancel" => Some(&["Ack"]),
        "reminders_set" => Some(&["Ack"]),
        "reply_later_list" => Some(&["ReplyQueue"]),
        "reply_later_set" => Some(&["Ack"]),
        "saved_searches_list" => Some(&["SavedSearches"]),
        "saved_searches_run" => Some(&["SearchResults"]),
        "saved_searches_unread_counts" => Some(&["SavedSearchUnreadCounts"]),
        "scheduled_sends_cancel" => Some(&["Ack"]),
        "scheduled_sends_create" => Some(&["Ack"]),
        "screener_decisions_clear" => Some(&["Ack"]),
        "screener_decisions_list" => Some(&["ScreenerDecisions"]),
        "screener_decisions_set" => Some(&["Ack"]),
        "screener_queue" => Some(&["ScreenerQueue"]),
        "semantic_backfill" => Some(&["SemanticStatus"]),
        "semantic_enable" => Some(&["SemanticStatus"]),
        "semantic_profile_install" => Some(&["SemanticStatus"]),
        "semantic_profile_use" => Some(&["SemanticStatus"]),
        "sender_profile" => Some(&["SenderProfile"]),
        "snippets_delete" => Some(&["Ack"]),
        "snippets_list" => Some(&["Snippets"]),
        "snippets_set" => Some(&["SnippetData"]),
        "thread_summarize" => Some(&["ThreadSummary"]),
        _ => None,
    }
}
