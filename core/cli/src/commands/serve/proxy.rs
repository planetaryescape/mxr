//! Reconcile only the exact Tailscale HTTPS port owned by this profile.
use super::state::Hosting;
use serde_json::Value;

pub(super) async fn command(program: &str, args: &[String]) -> anyhow::Result<String> {
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        tokio::process::Command::new(program)
            .args(args)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| anyhow::anyhow!("{program} timed out"))??;
    anyhow::ensure!(
        output.status.success(),
        "{program} failed; inspect its status and permissions (exit {})",
        output.status
    );
    Ok(String::from_utf8(output.stdout)?)
}

const HTTPS_PORTS: [u16; 4] = [443, 8443, 10443, 18443];
const MAC_APP_TAILSCALE: &str = "/Applications/Tailscale.app/Contents/MacOS/Tailscale";

fn tailscale_program() -> anyhow::Result<&'static str> {
    let program =
        if which::which("tailscale").is_err() && std::path::Path::new(MAC_APP_TAILSCALE).exists() {
            MAC_APP_TAILSCALE
        } else {
            "tailscale"
        };
    anyhow::ensure!(
        which::which(program).is_ok(),
        "Tailscale is not installed on this computer. mxr uses it as the private network between your devices. Install it from https://tailscale.com/download, sign in, then run this again"
    );
    Ok(program)
}

async fn tailscale(args: &[&str]) -> anyhow::Result<String> {
    let args: Vec<String> = args.iter().map(ToString::to_string).collect();
    command(tailscale_program()?, &args).await
}

pub(super) async fn status() -> anyhow::Result<Value> {
    Ok(serde_json::from_str(
        &tailscale(&["serve", "status", "--json"]).await?,
    )?)
}

async fn node_name() -> anyhow::Result<String> {
    const SIGNED_OUT: &str =
        "Tailscale is not signed in on this computer. Run `tailscale up`, then run this again";
    tailscale_program()?;
    let status: Value =
        serde_json::from_str(&tailscale(&["status", "--json"]).await.map_err(|error| {
            error.context(
                "Tailscale does not answer on this computer. Start it, then run this again. To check it: tailscale status",
            )
        })?)?;
    anyhow::ensure!(
        status.get("BackendState").and_then(Value::as_str) == Some("Running"),
        SIGNED_OUT
    );
    let host = status
        .pointer("/Self/DNSName")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim_end_matches('.');
    anyhow::ensure!(
        !host.is_empty(),
        "This computer has no name on your Tailscale network. Turn on MagicDNS at https://login.tailscale.com/admin/dns, then run this again"
    );
    anyhow::ensure!(
        status
            .get("CertDomains")
            .and_then(Value::as_array)
            .is_some_and(|domains| domains.iter().any(|domain| domain.as_str() == Some(host))),
        "HTTPS is off for your Tailscale network. Turn on HTTPS Certificates at https://login.tailscale.com/admin/dns, then run this again. mxr never changes your network settings"
    );
    Ok(host.to_owned())
}

fn port_is_free(serve: &Value, port: u16) -> bool {
    let port = port.to_string();
    let holds = |config: &Value| {
        config.get("TCP").and_then(|tcp| tcp.get(&port)).is_some()
            || ["Web", "AllowFunnel"].iter().any(|key| {
                config
                    .get(key)
                    .and_then(Value::as_object)
                    .is_some_and(|entries| {
                        entries.keys().any(|address| {
                            address.rsplit_once(':').map(|(_, p)| p) == Some(port.as_str())
                        })
                    })
            })
    };
    !holds(serve)
        && !serve
            .get("Foreground")
            .and_then(Value::as_object)
            .is_some_and(|sessions| sessions.values().any(holds))
}

pub(super) async fn free_origin() -> anyhow::Result<String> {
    let host = node_name().await?;
    let serve = status().await?;
    let port = HTTPS_PORTS
        .into_iter()
        .find(|port| port_is_free(&serve, *port))
        .ok_or_else(|| {
            anyhow::anyhow!("Tailscale already uses ports 443, 8443, 10443 and 18443 on this computer. Choose another: mxr serve setup --public-origin https://{host}:PORT")
        })?;
    super::hosting::normalize_origin(&format!("https://{host}:{port}"))
}

pub(super) fn port(config: &Hosting) -> anyhow::Result<u16> {
    url::Url::parse(&config.public_origin)?
        .port_or_known_default()
        .ok_or_else(|| anyhow::anyhow!("HTTPS port missing"))
}

pub(super) fn target(config: &Hosting) -> String {
    format!("http://{}", config.listen)
}

pub(super) fn inspect(value: &Value, config: &Hosting) -> anyhow::Result<bool> {
    let port = port(config)?.to_string();
    let tcp = value.get("TCP").and_then(|v| v.get(&port));
    let origin = url::Url::parse(&config.public_origin)?;
    let expected_address = format!("{}:{port}", origin.host_str().unwrap_or_default());
    let taken = format!(
        "Tailscale on this computer already uses port {port} for something else, and mxr does not replace it. See what: tailscale serve status. Choose another port: mxr serve setup --public-origin https://{}:PORT",
        origin.host_str().unwrap_or_default()
    );
    anyhow::ensure!(value.is_object(), "Unrecognized Serve configuration shape");
    anyhow::ensure!(
        value
            .get("AllowFunnel")
            .and_then(|f| f.get(&expected_address))
            .and_then(Value::as_bool)
            != Some(true),
        "Tailscale Funnel opens port {port} to the whole internet, and mxr shares mail only inside your network. Turn it off: tailscale funnel --https={port} off"
    );
    if let Some(foreground) = value.get("Foreground").and_then(Value::as_object) {
        for session in foreground.values() {
            let occupied = session.get("TCP").and_then(|v| v.get(&port)).is_some()
                || session
                    .get("Web")
                    .and_then(Value::as_object)
                    .is_some_and(|web| {
                        web.keys().any(|address| {
                            address.rsplit_once(':').map(|(_, p)| p) == Some(port.as_str())
                        })
                    });
            anyhow::ensure!(!occupied, "{taken}");
        }
    }
    let mut matching = false;
    if let Some(web) = value.get("Web").and_then(Value::as_object) {
        for (address, entry) in web {
            if address.rsplit_once(':').map(|(_, p)| p) != Some(port.as_str()) {
                continue;
            }
            anyhow::ensure!(address == &expected_address, "{taken}");
            let handlers = entry
                .get("Handlers")
                .and_then(Value::as_object)
                .ok_or_else(|| anyhow::anyhow!("Unrecognized Serve handler configuration"))?;
            anyhow::ensure!(
                handlers.len() == 1
                    && handlers
                        .get("/")
                        .and_then(|h| h.get("Proxy"))
                        .and_then(Value::as_str)
                        == Some(target(config).as_str()),
                "{taken}"
            );
            anyhow::ensure!(config.mapping_installed, "{taken}");
            matching = true;
        }
    }
    anyhow::ensure!(
        tcp.is_none()
            || (matching
                && tcp.and_then(|t| t.get("HTTPS")).and_then(Value::as_bool) == Some(true)),
        "{taken}"
    );
    Ok(matching)
}

pub(super) async fn prerequisites(config: &Hosting) -> anyhow::Result<()> {
    let host = node_name().await?;
    let origin = url::Url::parse(&config.public_origin)?;
    anyhow::ensure!(
        origin.host_str() == Some(host.as_str()),
        "The address must use this computer's Tailscale name: https://{host}:PORT. To use your own domain, put your own HTTPS proxy in front: https://mxr.sh/guides/hosted-mailbox-service/"
    );
    inspect(&self::status().await?, config)?;
    Ok(())
}

pub(super) async fn publish(config: &Hosting) -> anyhow::Result<()> {
    if inspect(&status().await?, config)? {
        return Ok(());
    }
    tailscale(&[
        "serve",
        "--bg",
        &format!("--https={}", port(config)?),
        &target(config),
    ])
    .await
    .map_err(|error| {
        error.context(if cfg!(target_os = "linux") {
            "Tailscale refused to open the private address. On Linux your user needs permission once: sudo tailscale set --operator=$USER. Then run mxr serve setup again"
        } else {
            "Tailscale refused to open the private address. Check `tailscale serve status`, then run mxr serve setup again"
        })
    })?;
    anyhow::ensure!(
        inspect(&status().await?, config)?,
        "Serve did not retain the owned mapping"
    );
    Ok(())
}

pub(super) async fn remove(config: &Hosting) -> anyhow::Result<()> {
    if !inspect(&status().await?, config)? {
        return Ok(());
    }
    tailscale(&["serve", &format!("--https={}", port(config)?), "off"]).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuses_other_handlers_and_an_unrecorded_matching_proxy() {
        let mut config: Hosting = serde_json::from_value(serde_json::json!({"version":1,"executable":"/bin/mxr","config_dir":"/cfg","data_dir":"/data","socket":"/sock","instance":"f","public_origin":"https://host.ts.net:8443","listen":"127.0.0.1:18741","workspace":{"workspace_id":"w","recovery_generation":"g"},"enabled":true,"daemon_enabled":true,"mapping_installed":false,"service_installed":false})).unwrap();
        let owned = serde_json::json!({"TCP":{"8443":{"HTTPS":true}},"Web":{"host.ts.net:8443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:18741"}}}}});
        assert!(inspect(&owned, &config).is_err());
        config.mapping_installed = true;
        assert!(inspect(&owned, &config).unwrap());
        let other = serde_json::json!({"TCP":{"443":{"HTTPS":true}},"Web":{"host.ts.net:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:9999"}}}}});
        assert!(!inspect(&other, &config).unwrap());
        let conflict = serde_json::json!({"TCP":{"8443":{"TCPForward":"127.0.0.1:33"}}});
        assert!(inspect(&conflict, &config).is_err());
        let foreground = serde_json::json!({"Foreground":{"session":{"TCP":{"8443":{"HTTPS":true}},"Web":{"host.ts.net:8443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:18741"}}}}}}});
        assert!(inspect(&foreground, &config).is_err());
        let public = serde_json::json!({"AllowFunnel":{"host.ts.net:8443":true}});
        assert!(inspect(&public, &config).is_err());
    }
}
