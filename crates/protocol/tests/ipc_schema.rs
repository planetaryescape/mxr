#![cfg(feature = "openapi")]

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use mxr_protocol::{
    ipc_wire_schema, ipc_wire_schema_json, IPC_FRAMING_DESCRIPTION, IPC_MAX_FRAME_BYTES,
    IPC_PROTOCOL_VERSION, IPC_SCHEMA_DIALECT, IPC_SCHEMA_ID, IPC_SUPPORTED_TRANSPORTS,
    MIN_COMPATIBLE_IPC_PROTOCOL_VERSION,
};
use serde_json::Value;

fn collect_refs(value: &Value, refs: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            if let Some(reference) = map.get("$ref").and_then(Value::as_str) {
                refs.push(reference.to_owned());
            }
            for child in map.values() {
                collect_refs(child, refs);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_refs(item, refs);
            }
        }
        _ => {}
    }
}

fn collect_discriminator_values(schema: &Value, tag: &str) -> BTreeSet<String> {
    let mut values = BTreeSet::new();
    let Some(variants) = schema.get("oneOf").and_then(Value::as_array) else {
        return values;
    };
    for variant in variants {
        if let Some(tag_values) = variant
            .pointer(&format!("/properties/{tag}/enum"))
            .and_then(Value::as_array)
        {
            for item in tag_values {
                if let Some(s) = item.as_str() {
                    values.insert(s.to_owned());
                }
            }
        }
        if let Some(all_of) = variant.get("allOf").and_then(Value::as_array) {
            for member in all_of {
                if let Some(tag_values) = member
                    .pointer(&format!("/properties/{tag}/enum"))
                    .and_then(Value::as_array)
                {
                    for item in tag_values {
                        if let Some(s) = item.as_str() {
                            values.insert(s.to_owned());
                        }
                    }
                }
            }
        }
    }
    values
}

#[test]
fn committed_ipc_schema_matches_live_exporter() {
    let schema_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdks/ipc-schema.json");
    let committed = fs::read_to_string(&schema_path).expect(
        "sdks/ipc-schema.json must exist; run bash scripts/dump-ipc-schema.sh to generate it",
    );
    let generated = ipc_wire_schema_json().expect("IPC wire schema serializes");
    assert!(
        committed == generated,
        "sdks/ipc-schema.json is out of date; run `bash scripts/dump-ipc-schema.sh` and commit the result"
    );
}

#[test]
fn ipc_schema_is_deterministic_and_sorted() {
    let first = ipc_wire_schema_json().expect("first export serializes");
    let second = ipc_wire_schema_json().expect("second export serializes");
    assert_eq!(first, second, "IPC schema export must be deterministic");

    let doc: Value = serde_json::from_str(&first).expect("schema parses");
    let defs = doc
        .get("$defs")
        .and_then(Value::as_object)
        .expect("$defs object present");
    let keys: Vec<&str> = defs.keys().map(String::as_str).collect();
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    assert_eq!(keys, sorted, "$defs keys must be sorted alphabetically");
}

#[test]
fn ipc_schema_exposes_wire_framing_metadata_and_core_definitions() {
    let doc = ipc_wire_schema();

    assert_eq!(
        doc.get("$schema").and_then(Value::as_str),
        Some(IPC_SCHEMA_DIALECT)
    );
    assert_eq!(doc.get("$id").and_then(Value::as_str), Some(IPC_SCHEMA_ID));
    assert_eq!(
        doc.get("$ref").and_then(Value::as_str),
        Some("#/$defs/IpcMessage")
    );
    assert_eq!(
        doc.get("protocol_version").and_then(Value::as_u64),
        Some(u64::from(IPC_PROTOCOL_VERSION))
    );
    assert_eq!(
        doc.get("min_compatible_protocol_version")
            .and_then(Value::as_u64),
        Some(u64::from(MIN_COMPATIBLE_IPC_PROTOCOL_VERSION))
    );
    assert_eq!(
        doc.get("framing").and_then(Value::as_str),
        Some(IPC_FRAMING_DESCRIPTION)
    );
    assert_eq!(
        doc.get("max_frame_bytes").and_then(Value::as_u64),
        Some(IPC_MAX_FRAME_BYTES as u64)
    );
    let transports: Vec<&str> = doc
        .get("transports")
        .and_then(Value::as_array)
        .expect("transports array present")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(transports, IPC_SUPPORTED_TRANSPORTS);

    let defs = doc
        .get("$defs")
        .and_then(Value::as_object)
        .expect("$defs object present");
    for required in [
        "IpcMessage",
        "IpcPayload",
        "Request",
        "Response",
        "ResponseData",
        "DaemonEvent",
        "ClientKind",
        "MutationCommand",
        "IpcErrorKind",
        "IpcCategory",
        "SequencedDaemonEvent",
    ] {
        assert!(
            defs.contains_key(required),
            "required IPC definition {required} missing from $defs"
        );
    }
}

#[test]
fn every_schema_reference_resolves_to_defs() {
    let doc = ipc_wire_schema();
    let defs = doc
        .get("$defs")
        .and_then(Value::as_object)
        .expect("$defs object present");

    let mut refs = Vec::new();
    collect_refs(&doc, &mut refs);
    assert!(!refs.is_empty(), "schema must contain $ref entries");

    for reference in refs {
        assert!(
            reference.starts_with("#/$defs/"),
            "unexpected $ref outside #/$defs/: {reference}"
        );
        if let Some(target) = reference.strip_prefix("#/$defs/") {
            assert!(
                defs.contains_key(target),
                "dangling $ref {reference}: missing {target} in $defs"
            );
        }
    }
}

#[test]
fn top_level_wire_discriminators_are_represented() {
    let doc = ipc_wire_schema();
    let defs = doc
        .get("$defs")
        .and_then(Value::as_object)
        .expect("$defs object present");

    let payload_tags = collect_discriminator_values(&defs["IpcPayload"], "type");
    assert_eq!(
        payload_tags,
        BTreeSet::from(["Request".into(), "Response".into(), "Event".into()])
    );

    let response_tags = collect_discriminator_values(&defs["Response"], "status");
    assert_eq!(response_tags, BTreeSet::from(["Ok".into(), "Error".into()]));

    let request_tags = collect_discriminator_values(&defs["Request"], "cmd");
    for expected in ["Ping", "DeclareClient", "RemoteRead"] {
        assert!(
            request_tags.contains(expected),
            "Request schema missing cmd variant {expected}"
        );
    }

    let response_data_tags = collect_discriminator_values(&defs["ResponseData"], "kind");
    for expected in ["Pong", "Ack"] {
        assert!(
            response_data_tags.contains(expected),
            "ResponseData schema missing kind variant {expected}"
        );
    }

    let event_tags = collect_discriminator_values(&defs["DaemonEvent"], "event");
    for expected in ["MailChanged", "NewMessages", "Unknown"] {
        assert!(
            event_tags.contains(expected),
            "DaemonEvent schema missing event variant {expected}"
        );
    }
}
