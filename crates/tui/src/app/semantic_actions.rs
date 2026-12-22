use super::*;
use mxr_client::{ops, Command};

impl App {
    pub(super) fn apply_semantic_action(&mut self, action: Action) {
        match action {
            Action::EnableSemantic => {
                self.queue_semantic_request(Command::EnableSemantic(ops::EnableSemantic {
                    enabled: true,
                }));
                self.status_message = Some("Enabling semantic search...".into());
            }
            Action::DisableSemantic => {
                self.queue_semantic_request(Command::EnableSemantic(ops::EnableSemantic {
                    enabled: false,
                }));
                self.status_message = Some("Disabling semantic search...".into());
            }
            Action::ReindexSemantic => {
                self.queue_semantic_request(Command::ReindexSemantic(ops::ReindexSemantic {
                    force: false,
                }));
                self.status_message = Some("Reindexing semantic search...".into());
            }
            Action::BackfillSemantic => {
                self.queue_semantic_request(Command::BackfillSemantic(ops::BackfillSemantic));
                self.status_message = Some("Backfilling semantic search...".into());
            }
            Action::InstallSemanticProfile(profile) => {
                self.queue_semantic_request(Command::InstallSemanticProfile(
                    ops::InstallSemanticProfile { profile },
                ));
                self.status_message = Some(format!(
                    "Installing semantic profile {}...",
                    profile.as_str()
                ));
            }
            Action::UseSemanticProfile(profile) => {
                self.queue_semantic_request(Command::UseSemanticProfile(ops::UseSemanticProfile {
                    profile,
                }));
                self.status_message =
                    Some(format!("Using semantic profile {}...", profile.as_str()));
            }
            _ => unreachable!("action routed to wrong handler"),
        }
    }

    pub(crate) fn queue_semantic_request(&mut self, request: mxr_client::Command) {
        self.modals.pending_semantic_dispatch.push(request);
    }

    pub(crate) fn take_pending_semantic_dispatch(&mut self) -> Vec<mxr_client::Command> {
        std::mem::take(&mut self.modals.pending_semantic_dispatch)
    }
}
