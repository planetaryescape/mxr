#![expect(
    clippy::unwrap_used,
    reason = "tests unwrap fixture setup for direct failures"
)]

use std::{fs, path::PathBuf};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read_manifest(path: &str) -> toml::Value {
    let manifest = fs::read_to_string(repo_root().join(path)).unwrap();
    toml::from_str(&manifest).unwrap()
}

#[test]
fn provider_crates_do_not_depend_on_compose() {
    let crates_dir = repo_root().join("crates");
    for entry in fs::read_dir(crates_dir).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("provider-") {
            continue;
        }

        let manifest_path = format!("crates/{name}/Cargo.toml");
        let manifest = read_manifest(&manifest_path);
        let dependencies = manifest
            .get("dependencies")
            .and_then(toml::Value::as_table)
            .unwrap();

        assert!(
            !dependencies.contains_key("mxr-compose"),
            "{manifest_path} still depends on mxr-compose"
        );
    }
}

#[test]
fn provider_send_crates_depend_on_outbound() {
    for manifest_path in [
        "crates/provider-gmail/Cargo.toml",
        "crates/provider-smtp/Cargo.toml",
    ] {
        let manifest = read_manifest(manifest_path);
        let dependencies = manifest
            .get("dependencies")
            .and_then(toml::Value::as_table)
            .unwrap();

        assert!(
            dependencies.contains_key("mxr-outbound"),
            "{manifest_path} should depend on mxr-outbound"
        );
    }
}

#[test]
fn vendored_async_imap_is_not_a_workspace_member() {
    assert!(
        !repo_root().join("vendor/async-imap").exists(),
        "vendor/async-imap should not remain in the repo once registry dependency is in use"
    );
}

#[test]
fn root_package_is_not_publishable_and_uses_registry_async_imap() {
    let manifest = read_manifest("Cargo.toml");
    let package = manifest
        .get("package")
        .and_then(toml::Value::as_table)
        .unwrap();
    assert_eq!(
        package.get("publish").and_then(toml::Value::as_bool),
        Some(false),
        "root mxr package should be publish = false (not distributed via crates.io)"
    );

    let async_imap = manifest
        .get("workspace")
        .and_then(toml::Value::as_table)
        .and_then(|workspace| workspace.get("dependencies"))
        .and_then(toml::Value::as_table)
        .and_then(|dependencies| dependencies.get("async-imap"))
        .and_then(toml::Value::as_table)
        .unwrap();

    assert!(
        !async_imap.contains_key("path"),
        "workspace async-imap dependency should come from the registry, not vendor/"
    );
    assert_eq!(
        async_imap.get("package").and_then(toml::Value::as_str),
        Some("mxr-async-imap")
    );

    let include = package
        .get("include")
        .and_then(toml::Value::as_array)
        .unwrap();
    assert!(
        !include
            .iter()
            .filter_map(toml::Value::as_str)
            .any(|item| item == "vendor/**"),
        "root package should not include vendor/** now that async-imap is no longer vendored"
    );
}

#[test]
fn only_the_rust_sdk_and_the_crates_it_needs_are_publishable() {
    let script = fs::read_to_string(repo_root().join("scripts/publish_crates.sh")).unwrap();
    let listed = script
        .lines()
        .find_map(|line| line.strip_prefix("crates=(")?.strip_suffix(')'))
        .unwrap();
    let mut listed: Vec<_> = listed.split(' ').map(str::to_owned).collect();
    listed.sort();

    let root = read_manifest("Cargo.toml");
    let members = root["workspace"]["members"].as_array().unwrap();
    let mut publishable = Vec::new();
    for member in members.iter().filter_map(toml::Value::as_str) {
        if member == "." {
            continue;
        }
        let path = format!("{member}/Cargo.toml");
        if !repo_root().join(&path).exists() {
            continue;
        }
        let manifest = read_manifest(&path);
        let package = manifest.get("package").unwrap();
        if package.get("publish").and_then(toml::Value::as_bool) != Some(false) {
            publishable.push(package["name"].as_str().unwrap().to_owned());
        }
    }
    publishable.sort();
    assert_eq!(publishable, listed);

    let internal: Vec<_> = read_manifest("sdks/rust/Cargo.toml")["dependencies"]
        .as_table()
        .unwrap()
        .keys()
        .filter(|name| name.starts_with("mxr-"))
        .cloned()
        .collect();
    assert!(internal.iter().all(|name| listed.contains(name)));
}

fn manifest_declares_dependency(manifest: &toml::Value, dep_name: &str) -> bool {
    let section_names = ["dependencies", "dev-dependencies", "build-dependencies"];
    if section_names.iter().any(|section| {
        manifest
            .get(section)
            .and_then(toml::Value::as_table)
            .is_some_and(|table| table.contains_key(dep_name))
    }) {
        return true;
    }
    manifest
        .get("target")
        .and_then(toml::Value::as_table)
        .is_some_and(|targets| {
            targets.values().any(|target| {
                section_names.iter().any(|section| {
                    target
                        .get(section)
                        .and_then(toml::Value::as_table)
                        .is_some_and(|table| table.contains_key(dep_name))
                })
            })
        })
}

#[test]
fn rodio_belongs_to_chime_player_crate_not_root_mxr() {
    let root = read_manifest("Cargo.toml");
    assert!(
        !manifest_declares_dependency(&root, "rodio"),
        "root mxr package should not depend on rodio"
    );

    let chime = read_manifest("crates/chime-player/Cargo.toml");
    let chime_deps = chime
        .get("dependencies")
        .and_then(toml::Value::as_table)
        .unwrap();
    assert!(
        chime_deps.contains_key("rodio"),
        "mxr-chime-player should own the rodio audio dependency"
    );
}

#[test]
fn only_mxr_binaries_default_to_the_dev_instance() {
    let root = read_manifest("Cargo.toml");
    let mut manifests = vec!["Cargo.toml".to_string()];
    for member in root["workspace"]["members"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(toml::Value::as_str)
    {
        if member != "." {
            manifests.push(format!("{member}/Cargo.toml"));
        }
    }
    let enables = |manifest: &toml::Value, table: &str| {
        manifest
            .get(table)
            .and_then(|table| table.get("mxr-config"))
            .map(|dependency| {
                dependency
                    .get("features")
                    .and_then(toml::Value::as_array)
                    .is_some_and(|features| {
                        features
                            .iter()
                            .any(|feature| feature.as_str() == Some("dev-instance"))
                    })
            })
    };
    for path in manifests {
        if !repo_root().join(&path).exists() {
            continue;
        }
        let manifest = read_manifest(&path);
        if path == "sdks/rust/Cargo.toml" {
            assert_eq!(enables(&manifest, "dependencies"), Some(false), "{path}");
            assert_eq!(enables(&manifest, "dev-dependencies"), Some(true), "{path}");
        } else if let Some(enabled) = enables(&manifest, "dependencies") {
            assert!(enabled, "{path} must enable mxr-config/dev-instance");
        }
    }
}
