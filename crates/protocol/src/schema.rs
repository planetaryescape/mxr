use std::collections::BTreeMap;

use serde_json::{Map, Value};
use utoipa::OpenApi;

use crate::{
    ClientKind, DaemonEvent, IpcCategory, IpcErrorKind, IpcMessage, IpcPayload, MutationCommand,
    Request, Response, ResponseData, SequencedDaemonEvent, IPC_MAX_FRAME_BYTES,
    IPC_PROTOCOL_VERSION, MIN_COMPATIBLE_IPC_PROTOCOL_VERSION,
};

pub const IPC_SCHEMA_DIALECT: &str = "https://json-schema.org/draft/2020-12/schema";
pub const IPC_SCHEMA_ID: &str = "https://mxr.sh/schemas/ipc-schema.json";
pub const IPC_FRAMING_DESCRIPTION: &str =
    "4-byte big-endian unsigned length prefix + UTF-8 JSON IpcMessage";
pub const IPC_SUPPORTED_TRANSPORTS: &[&str] = &["uds", "tcp", "wss"];

const OPENAPI_SCHEMA_REF_PREFIX: &str = "#/components/schemas/";
const JSON_SCHEMA_DEFS_REF_PREFIX: &str = "#/$defs/";

#[derive(OpenApi)]
#[openapi(components(schemas(
    IpcMessage,
    IpcPayload,
    Request,
    Response,
    ResponseData,
    DaemonEvent,
    ClientKind,
    MutationCommand,
    IpcErrorKind,
    IpcCategory,
    SequencedDaemonEvent,
)))]
struct IpcProtocolOpenApi;

fn rewrite_and_sort(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut sorted = BTreeMap::new();
            for (key, val) in map {
                let rewritten = if key == "$ref" {
                    match val {
                        Value::String(reference) => {
                            if let Some(name) = reference.strip_prefix(OPENAPI_SCHEMA_REF_PREFIX) {
                                Value::String(format!("{JSON_SCHEMA_DEFS_REF_PREFIX}{name}"))
                            } else {
                                Value::String(reference)
                            }
                        }
                        other => rewrite_and_sort(other),
                    }
                } else {
                    rewrite_and_sort(val)
                };
                sorted.insert(key, rewritten);
            }
            let mut out = Map::with_capacity(sorted.len());
            for (key, val) in sorted {
                out.insert(key, val);
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(rewrite_and_sort).collect()),
        other => other,
    }
}

/// Export the deterministic JSON Schema Draft 2020-12 contract for the mxr
/// daemon IPC wire protocol, including framing metadata and every reachable
/// schema under `$defs`.
pub fn ipc_wire_schema() -> Value {
    let doc = IpcProtocolOpenApi::openapi();
    let raw_defs = doc
        .components
        .and_then(|components| serde_json::to_value(components.schemas).ok())
        .unwrap_or_else(|| Value::Object(Map::new()));
    let defs = rewrite_and_sort(raw_defs);

    let root = serde_json::json!({
        "$schema": IPC_SCHEMA_DIALECT,
        "$id": IPC_SCHEMA_ID,
        "title": "mxr Daemon IPC Wire Protocol",
        "description": "Length-delimited JSON wire contract between the mxr daemon and native clients.",
        "protocol_version": IPC_PROTOCOL_VERSION,
        "min_compatible_protocol_version": MIN_COMPATIBLE_IPC_PROTOCOL_VERSION,
        "framing": IPC_FRAMING_DESCRIPTION,
        "max_frame_bytes": IPC_MAX_FRAME_BYTES,
        "transports": IPC_SUPPORTED_TRANSPORTS,
        "$ref": "#/$defs/IpcMessage",
        "$defs": defs,
    });

    rewrite_and_sort(root)
}

/// Serialize [`ipc_wire_schema`] as canonical pretty-printed JSON with a
/// trailing newline.
pub fn ipc_wire_schema_json() -> Result<String, serde_json::Error> {
    let mut rendered = serde_json::to_string_pretty(&ipc_wire_schema())?;
    rendered.push('\n');
    Ok(rendered)
}
