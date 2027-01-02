use std::process::Command;
use tempfile::TempDir;

fn web_key(root: &std::path::Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mxr"));
    cmd.args(["web", "key"])
        .env("HOME", root)
        .env("MXR_CONFIG_DIR", root.join("config"))
        .env("MXR_DATA_DIR", root.join("data"))
        .env("MXR_DAEMON_AUTOSTART", "off")
        .env("MXR_ACTIVITY", "off")
        .env_remove("MXR_DAEMON_ADDR")
        .env_remove("MXR_BRIDGE_TOKEN_PATH")
        .env_remove("MXR_WEB_BRIDGE_TOKEN");
    cmd
}

#[test]
fn prints_only_the_key_in_the_profile_without_a_daemon() {
    let temp = TempDir::new().expect("temp dir");
    let config = temp.path().join("config");
    std::fs::create_dir_all(&config).expect("config dir");
    std::fs::write(config.join("bridge-token"), "profile-key\n").expect("write key");

    let output = web_key(temp.path()).output().expect("run mxr web key");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), "profile-key\n");
}

#[test]
fn prints_the_key_from_the_configured_token_path() {
    let temp = TempDir::new().expect("temp dir");
    let config = temp.path().join("config");
    let custom = temp.path().join("custom-key");
    std::fs::create_dir_all(&config).expect("config dir");
    std::fs::write(config.join("bridge-token"), "profile-key\n").expect("write key");
    std::fs::write(&custom, "custom-key-value\n").expect("write custom key");
    std::fs::write(
        config.join("config.toml"),
        format!(
            "[bridge]\ntoken_path = {:?}\n",
            custom.display().to_string()
        ),
    )
    .expect("write config");

    let output = web_key(temp.path()).output().expect("run mxr web key");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "custom-key-value\n"
    );
}
