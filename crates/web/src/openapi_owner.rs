use utoipa::openapi::path::{HttpMethod, Operation, ParameterBuilder, ParameterIn, PathItem};
use utoipa::openapi::schema::{ObjectBuilder, Type};
use utoipa::openapi::{OpenApi, Required};
use utoipa::Modify;

const COMPOSE_SESSION: &str = "/api/v1/mail/compose/session";

const OWNER_OPERATIONS: &[(HttpMethod, &str)] = &[
    (HttpMethod::Get, "/api/v1/mail/drafts"),
    (HttpMethod::Get, "/api/v1/mail/drafts/sync-status"),
    (
        HttpMethod::Get,
        "/api/v1/mail/drafts/{draft_id}/sync-status",
    ),
    (
        HttpMethod::Post,
        "/api/v1/mail/drafts/{draft_id}/retry-sync",
    ),
    (
        HttpMethod::Post,
        "/api/v1/mail/drafts/{draft_id}/resolve-conflict",
    ),
    (HttpMethod::Post, "/api/v1/mail/drafts/save-local"),
    (
        HttpMethod::Post,
        "/api/v1/mail/drafts/{draft_id}/reset-orphan",
    ),
    (
        HttpMethod::Post,
        "/api/v1/mail/drafts/{draft_id}/send-stored",
    ),
    (HttpMethod::Delete, "/api/v1/mail/drafts/{draft_id}/stored"),
    (HttpMethod::Get, "/api/v1/mail/send-outcomes/{operation_id}"),
    (
        HttpMethod::Post,
        "/api/v1/mail/send-outcomes/{operation_id}/recover",
    ),
    (HttpMethod::Post, "/api/v1/mail/scheduled-sends"),
    (
        HttpMethod::Delete,
        "/api/v1/mail/scheduled-sends/{draft_id}",
    ),
    (HttpMethod::Post, "/api/v1/mail/recovery/activate"),
    (HttpMethod::Post, "/api/v1/mail/recovery/prepare-draft"),
];

pub(crate) struct WorkspaceOwnerHeader;

impl Modify for WorkspaceOwnerHeader {
    fn modify(&self, openapi: &mut OpenApi) {
        for (path, item) in &mut openapi.paths.paths {
            let compose = path.starts_with(COMPOSE_SESSION);
            for (method, operation) in operations(item) {
                if compose
                    || OWNER_OPERATIONS
                        .iter()
                        .any(|(m, p)| *m == method && p == path)
                {
                    require_owner(operation);
                }
            }
        }
    }
}

fn operations(item: &mut PathItem) -> impl Iterator<Item = (HttpMethod, &mut Operation)> {
    [
        (HttpMethod::Get, item.get.as_mut()),
        (HttpMethod::Post, item.post.as_mut()),
        (HttpMethod::Put, item.put.as_mut()),
        (HttpMethod::Patch, item.patch.as_mut()),
        (HttpMethod::Delete, item.delete.as_mut()),
    ]
    .into_iter()
    .filter_map(|(method, operation)| Some((method, operation?)))
}

fn require_owner(operation: &mut Operation) {
    operation.parameters.get_or_insert_with(Vec::new).push(
        ParameterBuilder::new()
            .name("X-Mxr-Workspace")
            .parameter_in(ParameterIn::Header)
            .required(Required::True)
            .description(Some(
                "JSON object `{\"workspace_id\", \"recovery_generation\"}` that names the \
                 mailbox this call belongs to. Read it from \
                 `GET /api/v1/mail/archive-operations/workspace`. Without it the bridge \
                 returns 409 `workspace_owner_required`; when it no longer matches, \
                 409 `workspace_conflict`.",
            ))
            .schema(Some(ObjectBuilder::new().schema_type(Type::String).build()))
            .build()
            .into(),
    );
}
