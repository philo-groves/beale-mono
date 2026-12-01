use serde_json::Value;
use std::{net::SocketAddr, path::PathBuf, time::Duration};
use tokio::{process::Command, time::timeout};

const DEFAULT_HTTPS_PORT: u16 = 43832;
const MAX_OUTPUT: usize = 2_000_000;

fn commands() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(command) = std::env::var_os("BEALE_TAILSCALE_COMMAND") {
        candidates.push(PathBuf::from(command));
    }
    if let Some(program_files) = std::env::var_os("ProgramFiles") {
        candidates.push(
            PathBuf::from(program_files)
                .join("Tailscale")
                .join("tailscale.exe"),
        );
    }
    candidates.push(PathBuf::from("tailscale.exe"));
    candidates
}

async fn command_output(command: &PathBuf, args: &[&str], seconds: u64) -> Result<Vec<u8>, String> {
    let output = timeout(
        Duration::from_secs(seconds),
        Command::new(command).args(args).kill_on_drop(true).output(),
    )
    .await
    .map_err(|_| "Tailscale command timed out.".to_owned())?
    .map_err(|_| "Tailscale CLI is unavailable.".to_owned())?;
    if !output.status.success()
        || output.stdout.len() > MAX_OUTPUT
        || output.stderr.len() > MAX_OUTPUT
    {
        return Err("Tailscale command failed. Check that Tailscale Serve and HTTPS are enabled on this host.".to_owned());
    }
    Ok(output.stdout)
}

fn self_dns_name(status: &Value) -> Result<&str, String> {
    if status.get("BackendState").and_then(Value::as_str) != Some("Running") {
        return Err("Tailscale is not connected on this host.".to_owned());
    }
    let dns = status
        .get("Self")
        .and_then(|value| value.get("DNSName"))
        .and_then(Value::as_str)
        .map(|value| value.trim_end_matches('.'))
        .ok_or("Tailscale MagicDNS is unavailable.".to_owned())?;
    if dns.len() > 253 || !dns.ends_with(".ts.net") || dns.split('.').any(str::is_empty) {
        return Err("Tailscale MagicDNS is unavailable.".to_owned());
    }
    Ok(dns)
}

fn serve_status(config: &Value, host: &str, port: u16, target: &str) -> Result<bool, String> {
    let port_key = port.to_string();
    let web_key = format!("{host}:{port}");
    let tcp = config.get("TCP").and_then(|tcp| tcp.get(&port_key));
    let web = config.get("Web").and_then(|web| web.get(&web_key));
    if tcp.is_none() && web.is_none() {
        return Ok(false);
    }
    if tcp
        .and_then(|entry| entry.get("HTTPS"))
        .and_then(Value::as_bool)
        == Some(true)
        && web
            .and_then(|entry| entry.get("Handlers"))
            .and_then(|handlers| handlers.get("/"))
            .and_then(|handler| handler.get("Proxy"))
            .and_then(Value::as_str)
            == Some(target)
    {
        return Ok(true);
    }
    Err("This Tailscale HTTPS port is already used by another service.".to_owned())
}

async fn read_serve_config(command: &PathBuf) -> Result<Value, String> {
    let bytes = command_output(command, &["serve", "status", "--json"], 5).await?;
    serde_json::from_slice(&bytes).map_err(|_| "Tailscale Serve status is invalid.".to_owned())
}

/// Expose only the app server's loopback listener to its tailnet. Existing
/// routes on the selected port are never replaced.
pub(super) async fn ensure(addr: SocketAddr) -> Result<u16, String> {
    let port = match std::env::var("BEALE_V2_FLEET_HTTPS_PORT") {
        Ok(value) => value
            .parse::<u16>()
            .ok()
            .filter(|port| *port > 0)
            .ok_or("BEALE_V2_FLEET_HTTPS_PORT is invalid.".to_owned())?,
        Err(std::env::VarError::NotPresent) => DEFAULT_HTTPS_PORT,
        Err(std::env::VarError::NotUnicode(_)) => {
            return Err("BEALE_V2_FLEET_HTTPS_PORT is invalid.".to_owned());
        }
    };
    let mut selected = None;
    for command in commands() {
        match command_output(&command, &["status", "--json"], 5).await {
            Ok(bytes) => {
                selected = Some((command, bytes));
                break;
            }
            Err(error) if error == "Tailscale CLI is unavailable." => continue,
            Err(error) => return Err(error),
        }
    }
    let (command, status_bytes) = selected.ok_or("Tailscale CLI is unavailable.".to_owned())?;
    let status: Value = serde_json::from_slice(&status_bytes)
        .map_err(|_| "Tailscale status is invalid.".to_owned())?;
    let host = self_dns_name(&status)?;
    let target = format!("http://{addr}");
    if serve_status(&read_serve_config(&command).await?, host, port, &target)? {
        return Ok(port);
    }
    let https = format!("--https={port}");
    command_output(&command, &["serve", "--bg", &https, &target], 15).await?;
    if serve_status(&read_serve_config(&command).await?, host, port, &target)? {
        Ok(port)
    } else {
        Err("Tailscale Serve did not retain the app-server link.".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_recognizes_matching_proxy_and_preserves_other_services() {
        let host = "node.example.ts.net";
        let target = "http://127.0.0.1:43831";
        assert!(!serve_status(&serde_json::json!({}), host, 43832, target).unwrap());
        let own = serde_json::json!({
            "TCP": {"43832": {"HTTPS": true}},
            "Web": {"node.example.ts.net:43832": {"Handlers": {"/": {"Proxy": target}}}}
        });
        assert!(serve_status(&own, host, 43832, target).unwrap());
        assert!(serve_status(&own, host, 43832, "http://127.0.0.1:49999").is_err());
        assert!(
            serve_status(
                &serde_json::json!({"TCP": {"43832": {"HTTPS": true}}}),
                host,
                43832,
                target
            )
            .is_err()
        );
    }

    #[test]
    fn status_requires_a_running_tailnet_and_valid_magicdns() {
        let connected = serde_json::json!({"BackendState": "Running", "Self": {"DNSName": "node.example.ts.net."}});
        assert_eq!(self_dns_name(&connected).unwrap(), "node.example.ts.net");
        assert!(self_dns_name(&serde_json::json!({"BackendState": "Stopped"})).is_err());
        assert!(
            self_dns_name(
                &serde_json::json!({"BackendState": "Running", "Self": {"DNSName": "example.test"}})
            )
            .is_err()
        );
    }
}
