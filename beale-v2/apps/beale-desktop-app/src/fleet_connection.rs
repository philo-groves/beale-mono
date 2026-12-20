//! Desktop-owned app-server connections. Hive control pairings may be registered
//! with the trusted leader for host-owned execution; provider credentials stay local.

use beale_contracts::{
    FLEET_DESCRIPTOR_PATH, FLEET_PAIR_PATH, FLEET_PAIRING_ADMIN_PATH, FLEET_TOTP_PROVISION_PATH,
    FLEET_VIRTUAL_MACHINE_SETTINGS_PATH, FLEET_VIRTUAL_MACHINES_PATH, PROTOBUF_CONTENT_TYPE,
    PROTOCOL_MAJOR, PROTOCOL_MINOR, SERVICE_NAME,
    hive::{self, GrantRequest, GrantResponse, JoinRequest, JoinResponse, Peer, PeersResponse},
    hive::{HOST_IDENTITY_PATH, HOST_IDENTITY_VERSION, HostIdentityDescriptor, HostNameUpdate},
    v1::{
        FleetAppServerDescriptor, FleetCpuArchitecture, FleetPairingAdminAction,
        FleetPairingAdminRequest, FleetPairingRequest, FleetPairingResponse, FleetPairingStatus,
        FleetSetVirtualMachineSettingsRequest, FleetSystemResources, FleetTotpProvisioningResponse,
        FleetVirtualMachine, FleetVirtualMachinesResponse,
    },
};
use futures_util::future::join_all;
use prost::Message;
use reqwest::{Client, header::CONTENT_TYPE};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tokio::{process::Command, time::timeout};
use url::Url;

const MAX_CONNECTIONS: usize = 32;
pub(crate) const NEEDS_PAIRING: &str = "Pair this Desktop with this app server to manage its virtual machines, browsers and containers: add it again with an authenticator code.";

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct FleetServer {
    pub(crate) id: String,
    pub(crate) endpoint: String,
    token: String,
    pub(crate) host_name: String,
    pub(crate) display_name: String,
    pub(crate) os_name: String,
    pub(crate) os_vendor: String,
    #[serde(skip)]
    pub(crate) cpu_architecture: i32,
    pub(crate) protocol_major: u32,
    pub(crate) protocol_minor: u32,
    pub(crate) enabled: bool,
    /// The token is this Desktop's own pairing with the app server, obtained
    /// with an authenticator code. Otherwise it is the Hive member token the
    /// local app server uses, which cannot manage the remote host's settings.
    #[serde(default)]
    pub(crate) operator: bool,
    #[serde(skip)]
    pub(crate) condition: String,
    #[serde(skip)]
    pub(crate) condition_detail: String,
    #[serde(skip)]
    pub(crate) resources: Option<FleetSystemResources>,
}

#[derive(Serialize, Deserialize)]
struct SavedConnections {
    version: u32,
    #[serde(default)]
    local_display_name: String,
    servers: Vec<FleetServer>,
}

pub(crate) struct FleetSnapshot {
    pub(crate) local: FleetServer,
    pub(crate) servers: Vec<FleetServer>,
    pub(crate) sync_error: String,
}

#[derive(Clone)]
pub(crate) struct VirtualMachineItem {
    pub(crate) host_id: String,
    pub(crate) host_name: String,
    pub(crate) machine: FleetVirtualMachine,
}

pub(crate) struct VirtualMachineSnapshot {
    pub(crate) items: Vec<VirtualMachineItem>,
    pub(crate) servers: Vec<FleetServer>,
    pub(crate) error: String,
}

#[derive(Clone)]
pub(crate) struct VirtualMachineMutation {
    pub(crate) host_id: String,
    pub(crate) id: String,
    pub(crate) enabled: bool,
    pub(crate) all_workspaces: bool,
    pub(crate) workspace_ids: Vec<String>,
    pub(crate) used_for_discovery: bool,
    pub(crate) used_for_validation: bool,
    pub(crate) max_concurrent_agents: u32,
    pub(crate) guest_username: String,
    pub(crate) guest_password: String,
}

#[derive(Clone, Debug)]
pub(crate) struct TailnetDevice {
    pub(crate) dns_name: String,
    pub(crate) host_name: String,
    pub(crate) os_name: String,
    pub(crate) online: bool,
}

pub(crate) enum Mutation {
    Connect {
        endpoint: String,
        code: String,
        display_name: String,
    },
    Update {
        id: String,
        enabled: bool,
        display_name: String,
    },
    Remove {
        id: String,
    },
    UpdateLocalName {
        display_name: String,
    },
}

pub(crate) enum MutationResult {
    Saved(Box<FleetServer>),
    Removed(String),
    LocalName(String),
}

fn preference_path() -> Result<PathBuf, String> {
    let root = if let Some(path) = std::env::var_os("BEALE_V2_HOME") {
        PathBuf::from(path)
    } else {
        PathBuf::from(
            std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
                .ok_or("Home directory is unavailable.")?,
        )
        .join(".beale")
        .join("v2")
    };
    Ok(root.join("desktop-fleet.json"))
}

fn valid_text(value: &str, max: usize) -> bool {
    !value.trim().is_empty()
        && value.len() <= max
        && value.chars().all(|character| !character.is_control())
}

pub(crate) fn normalize_endpoint(value: &str) -> Result<(String, String, u16), String> {
    let url = Url::parse(value.trim()).map_err(|_| "Enter a Tailscale HTTPS URL.".to_owned())?;
    let host = url.host_str().ok_or("Enter a Tailscale HTTPS URL.")?;
    let valid_host = host.ends_with(".ts.net")
        && host.split('.').all(|part| {
            !part.is_empty()
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        });
    if url.scheme() != "https"
        || !valid_host
        || url.username() != ""
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("Enter a Tailscale HTTPS origin ending in .ts.net.".to_owned());
    }
    let port = url
        .port_or_known_default()
        .ok_or("Invalid Tailscale port.")?;
    Ok((url.origin().ascii_serialization(), host.to_owned(), port))
}

fn valid_server(server: &FleetServer) -> bool {
    uuid::Uuid::parse_str(&server.id).is_ok()
        && normalize_endpoint(&server.endpoint)
            .is_ok_and(|(endpoint, _, _)| endpoint == server.endpoint)
        && server.token.len() == 64
        && server.token.bytes().all(|byte| byte.is_ascii_hexdigit())
        && valid_text(&server.host_name, 100)
        && (server.display_name.is_empty() || valid_text(&server.display_name, 80))
        && valid_text(&server.os_name, 40)
        && valid_text(&server.os_vendor, 40)
        && server.protocol_major > 0
}

fn read_at(path: &Path) -> Result<SavedConnections, String> {
    let bytes = match std::fs::metadata(path) {
        Ok(metadata) if metadata.len() <= 65_536 => {
            std::fs::read(path).map_err(|_| "Could not read saved Hive connections.".to_owned())?
        }
        Ok(_) => return Err("Saved Hive connections are too large.".to_owned()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(SavedConnections {
                version: 1,
                local_display_name: String::new(),
                servers: Vec::new(),
            });
        }
        Err(_) => return Err("Could not read saved Hive connections.".to_owned()),
    };
    let saved: SavedConnections = serde_json::from_slice(&bytes)
        .map_err(|_| "Saved Hive connections are invalid.".to_owned())?;
    if saved.version != 1
        || (!saved.local_display_name.is_empty() && !valid_text(&saved.local_display_name, 80))
        || saved.servers.len() > MAX_CONNECTIONS
        || !saved.servers.iter().all(valid_server)
        || saved
            .servers
            .iter()
            .map(|server| &server.id)
            .collect::<HashSet<_>>()
            .len()
            != saved.servers.len()
        || saved
            .servers
            .iter()
            .map(|server| &server.endpoint)
            .collect::<HashSet<_>>()
            .len()
            != saved.servers.len()
    {
        return Err("Saved Hive connections are invalid.".to_owned());
    }
    Ok(SavedConnections {
        version: 1,
        local_display_name: saved.local_display_name,
        servers: saved
            .servers
            .into_iter()
            .map(|mut server| {
                server.condition = if server.enabled {
                    "Checking"
                } else {
                    "Disabled"
                }
                .to_owned();
                server.condition_detail = if server.enabled {
                    "Checking connection."
                } else {
                    "Connection disabled."
                }
                .to_owned();
                server
            })
            .collect(),
    })
}

fn write_at(path: &Path, saved: &SavedConnections) -> Result<(), String> {
    let parent = path.parent().ok_or("Hive preferences path is invalid.")?;
    std::fs::create_dir_all(parent)
        .map_err(|_| "Could not create Hive preferences directory.".to_owned())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))
            .map_err(|_| "Could not protect Hive preferences directory.".to_owned())?;
    }
    let bytes =
        serde_json::to_vec(saved).map_err(|_| "Could not encode Hive preferences.".to_owned())?;
    let temporary = parent.join(format!("desktop-fleet-{}.tmp", uuid::Uuid::new_v4()));
    std::fs::write(&temporary, bytes).map_err(|_| "Could not save Hive preferences.".to_owned())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o600))
            .map_err(|_| "Could not protect Hive preferences.".to_owned())?;
    }
    #[cfg(windows)]
    {
        let user =
            std::env::var("USERNAME").map_err(|_| "Windows user is unavailable.".to_owned())?;
        let domain =
            std::env::var("USERDOMAIN").map_err(|_| "Windows domain is unavailable.".to_owned())?;
        let status = std::process::Command::new("icacls")
            .arg(&temporary)
            .arg("/inheritance:r")
            .arg("/grant:r")
            .arg(format!("{domain}\\{user}:F"))
            .output()
            .map_err(|_| "Could not protect Hive preferences.".to_owned())?;
        if !status.status.success() {
            return Err("Could not protect Hive preferences.".to_owned());
        }
    }
    std::fs::rename(&temporary, path).map_err(|_| "Could not replace Hive preferences.".to_owned())
}

fn read_saved() -> Result<SavedConnections, String> {
    read_at(&preference_path()?)
}

#[derive(Deserialize)]
struct TailnetStatus {
    #[serde(rename = "BackendState")]
    backend_state: String,
    #[serde(rename = "Self")]
    self_peer: TailnetPeer,
    #[serde(rename = "Peer", default)]
    peers: HashMap<String, TailnetPeer>,
}

#[derive(Deserialize)]
struct TailnetPeer {
    #[serde(rename = "DNSName", default)]
    dns_name: String,
    #[serde(rename = "HostName", default)]
    host_name: String,
    #[serde(rename = "OS", default)]
    os_name: String,
    #[serde(rename = "Online", default)]
    online: bool,
    #[serde(rename = "TailscaleIPs", default)]
    ips: Vec<String>,
}

fn devices_from_status(status: &TailnetStatus) -> Result<Vec<TailnetDevice>, String> {
    if status.backend_state != "Running" {
        return Err("Tailscale is not connected.".to_owned());
    }
    let self_name = status
        .self_peer
        .dns_name
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if self_name.len() > 253 {
        return Err("Tailscale MagicDNS is unavailable.".to_owned());
    }
    normalize_endpoint(&format!("https://{self_name}"))
        .map_err(|_| "Tailscale MagicDNS is unavailable.".to_owned())?;
    let (_, tailnet) = self_name
        .split_once('.')
        .ok_or("Tailscale MagicDNS is unavailable.")?;
    let mut devices = status
        .peers
        .values()
        .filter_map(|peer| {
            let dns_name = peer.dns_name.trim_end_matches('.').to_ascii_lowercase();
            if dns_name.len() > 253
                || dns_name.split_once('.').map(|(_, suffix)| suffix) != Some(tailnet)
                || normalize_endpoint(&format!("https://{dns_name}")).is_err()
            {
                return None;
            }
            let host_name = if valid_text(&peer.host_name, 100) {
                peer.host_name.clone()
            } else {
                dns_name.split('.').next()?.to_owned()
            };
            let os_name = match peer.os_name.to_ascii_lowercase().as_str() {
                "windows" => "Windows".to_owned(),
                "darwin" | "macos" => "macOS".to_owned(),
                "linux" => "Linux".to_owned(),
                "ios" => "iOS".to_owned(),
                "android" => "Android".to_owned(),
                _ if valid_text(&peer.os_name, 40) => peer.os_name.clone(),
                _ => "Other".to_owned(),
            };
            Some(TailnetDevice {
                dns_name,
                host_name,
                os_name,
                online: peer.online,
            })
        })
        .collect::<Vec<_>>();
    devices.sort_by(|left, right| {
        right.online.cmp(&left.online).then_with(|| {
            left.host_name
                .to_ascii_lowercase()
                .cmp(&right.host_name.to_ascii_lowercase())
        })
    });
    let mut seen = HashSet::new();
    devices.retain(|device| seen.insert(device.dns_name.clone()));
    devices.truncate(128);
    Ok(devices)
}

pub(crate) async fn import_devices() -> Result<Vec<TailnetDevice>, String> {
    devices_from_status(&tailnet_status().await?)
}

pub(crate) fn imported_endpoint(device: &TailnetDevice, port_text: &str) -> Result<String, String> {
    let port = port_text
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|port| *port > 0)
        .ok_or("Enter a valid HTTPS port.")?;
    normalize_endpoint(&format!("https://{}:{port}", device.dns_name))
        .map(|(endpoint, _, _)| endpoint)
}

fn peer_ip(status: &TailnetStatus, host: &str) -> Result<IpAddr, String> {
    if status.backend_state != "Running" {
        return Err("Tailscale is not connected.".to_owned());
    }
    let self_name = status
        .self_peer
        .dns_name
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let tailnet = self_name
        .split_once('.')
        .map(|(_, tailnet)| tailnet)
        .ok_or("Tailscale MagicDNS is unavailable.")?;
    if !self_name.ends_with(".ts.net")
        || host.split_once('.').map(|(_, name)| name) != Some(tailnet)
    {
        return Err("App server is outside this Tailscale network.".to_owned());
    }
    let peer = status
        .peers
        .values()
        .find(|peer| {
            peer.dns_name
                .trim_end_matches('.')
                .eq_ignore_ascii_case(host)
        })
        .ok_or("App server is not a Tailscale peer.")?;
    // Tailscale's Online flag can lag behind peer reachability. Keep the
    // same-tailnet identity and pinned address checks, then let the HTTPS
    // request establish whether the app server is actually reachable.
    peer.ips
        .iter()
        .find_map(|value| value.parse().ok())
        .ok_or("Tailscale peer address is unavailable.".to_owned())
}

async fn tailnet_status() -> Result<TailnetStatus, String> {
    for candidate in tailscale_candidates() {
        let result = timeout(
            Duration::from_secs(5),
            Command::new(candidate)
                .args(["status", "--json"])
                .kill_on_drop(true)
                .output(),
        )
        .await;
        match result {
            Ok(Ok(output)) if output.status.success() && output.stdout.len() <= 2_000_000 => {
                return serde_json::from_slice(&output.stdout)
                    .map_err(|_| "Tailscale status is invalid.".to_owned());
            }
            Ok(Err(error)) if error.kind() == std::io::ErrorKind::NotFound => continue,
            _ => break,
        }
    }
    Err("Tailscale status is unavailable.".to_owned())
}

fn tailscale_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(command) = std::env::var_os("BEALE_TAILSCALE_COMMAND") {
        candidates.push(PathBuf::from(command));
    }
    #[cfg(target_os = "windows")]
    if let Some(program_files) = std::env::var_os("ProgramFiles") {
        candidates.push(
            PathBuf::from(program_files)
                .join("Tailscale")
                .join("tailscale.exe"),
        );
    }
    #[cfg(target_os = "macos")]
    candidates.extend(
        [
            "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
            "/opt/homebrew/bin/tailscale",
            "/usr/local/bin/tailscale",
        ]
        .into_iter()
        .map(PathBuf::from),
    );
    candidates.push(PathBuf::from(if cfg!(windows) {
        "tailscale.exe"
    } else {
        "tailscale"
    }));
    candidates
}

#[derive(Debug, PartialEq, Eq)]
enum ServeStatus {
    Missing,
    Current,
    StaleLoopback(SocketAddr),
}

fn loopback_proxy(value: &str) -> Option<SocketAddr> {
    let addr: SocketAddr = value
        .strip_prefix("http://")?
        .trim_end_matches('/')
        .parse()
        .ok()?;
    addr.ip().is_loopback().then_some(addr)
}

async fn stale_listener_unreachable(addr: SocketAddr) -> bool {
    match timeout(Duration::from_secs(1), tokio::net::TcpStream::connect(addr)).await {
        Ok(Ok(_)) => false,
        Ok(Err(error)) => matches!(
            error.kind(),
            std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::TimedOut
        ),
        Err(_) => true,
    }
}

fn serve_status(
    config: &serde_json::Value,
    host: &str,
    port: u16,
    target: &str,
) -> Result<ServeStatus, String> {
    let port_key = port.to_string();
    let web_key = format!("{host}:{port}");
    let tcp = config.get("TCP").and_then(|tcp| tcp.get(&port_key));
    let web = config.get("Web").and_then(|web| web.get(&web_key));
    if tcp.is_none() && web.is_none() {
        return Ok(ServeStatus::Missing);
    }
    let https = tcp
        .and_then(|entry| entry.get("HTTPS"))
        .and_then(|value| value.as_bool())
        == Some(true);
    let handlers = web
        .and_then(|entry| entry.get("Handlers"))
        .and_then(|handlers| handlers.as_object());
    let proxy = handlers
        .and_then(|handlers| handlers.get("/"))
        .and_then(|handler| handler.get("Proxy"))
        .and_then(|proxy| proxy.as_str());
    let sole_port_route = config
        .get("Web")
        .and_then(|value| value.as_object())
        .is_some_and(|routes| {
            routes
                .keys()
                .filter(|key| {
                    key.rsplit_once(':')
                        .is_some_and(|(_, value)| value == port_key)
                })
                .count()
                == 1
        })
        && tcp
            .and_then(|entry| entry.as_object())
            .is_some_and(|entry| entry.len() == 1);
    if https && let (Some(proxy), Some(desired)) = (proxy, loopback_proxy(target)) {
        if loopback_proxy(proxy) == Some(desired) {
            return Ok(ServeStatus::Current);
        }
        if sole_port_route
            && handlers.is_some_and(|handlers| handlers.len() == 1)
            && let Some(old) = loopback_proxy(proxy)
        {
            return Ok(ServeStatus::StaleLoopback(old));
        }
    }
    Err("The selected Tailscale Serve HTTPS port is already used by another service.".to_owned())
}

async fn serve_config(command: &Path) -> Result<serde_json::Value, String> {
    let output = timeout(
        Duration::from_secs(5),
        Command::new(command)
            .args(["serve", "status", "--json"])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| "Tailscale Serve status timed out.".to_owned())?
    .map_err(|_| "Tailscale Serve status is unavailable.".to_owned())?;
    if !output.status.success() || output.stdout.len() > 2_000_000 {
        return Err("Tailscale Serve status is unavailable.".to_owned());
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|_| "Tailscale Serve status is invalid.".to_owned())
}

/// Opening the local authenticator QR prepares the private HTTPS link needed
/// by other Beale clients. An occupied Serve port is never overwritten.
pub(crate) async fn ensure_local_serve() -> Result<(), String> {
    let status = tailnet_status().await?;
    let endpoint = local_endpoint(&status)
        .ok_or("Set a valid Tailscale Serve HTTPS port before pairing.".to_owned())?;
    let (_, host, port) = normalize_endpoint(&endpoint)?;
    let addr = crate::connection::configured_addr()
        .map_err(|_| "Invalid local app-server address.".to_owned())?;
    let target = format!("http://{addr}");
    let command = tailscale_candidates()
        .into_iter()
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| {
            PathBuf::from(if cfg!(windows) {
                "tailscale.exe"
            } else {
                "tailscale"
            })
        });
    let config = serve_config(&command).await?;
    match serve_status(&config, &host, port, &target)? {
        ServeStatus::Current => return Ok(()),
        ServeStatus::StaleLoopback(old) if !stale_listener_unreachable(old).await => {
            return Err(
                "The selected Tailscale Serve HTTPS port is already used by another service."
                    .to_owned(),
            );
        }
        ServeStatus::Missing | ServeStatus::StaleLoopback(_) => {}
    }
    let output = timeout(
        Duration::from_secs(15),
        Command::new(&command)
            .args(["serve", "--bg", &format!("--https={port}"), &target])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| {
        "Tailscale Serve setup timed out. Configure Serve on this host and reopen this QR code."
            .to_owned()
    })?
    .map_err(|_| {
        "Could not start Tailscale Serve. Configure Serve on this host and reopen this QR code."
            .to_owned()
    })?;
    if !output.status.success() {
        return Err("Could not start Tailscale Serve. Enable HTTPS for this tailnet if prompted, then reopen this QR code.".to_owned());
    }
    if serve_status(&serve_config(&command).await?, &host, port, &target)? == ServeStatus::Current {
        Ok(())
    } else {
        Err("Tailscale Serve did not retain the app-server link. Configure Serve on this host and reopen this QR code.".to_owned())
    }
}

pub(crate) async fn read_bounded(response: reqwest::Response) -> Result<Vec<u8>, String> {
    read_limited(response, 8_192).await
}

pub(crate) async fn read_limited(
    mut response: reqwest::Response,
    limit: usize,
) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "App-server response was interrupted.".to_owned())?
    {
        if bytes.len() + chunk.len() > limit {
            return Err("App-server response is too large.".to_owned());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn remote_client(endpoint: &str, status: &TailnetStatus) -> Result<Client, String> {
    let (_, host, port) = normalize_endpoint(endpoint)?;
    let address = SocketAddr::new(peer_ip(status, &host)?, port);
    Client::builder()
        .resolve(&host, address)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|_| "Could not initialize Tailscale connection.".to_owned())
}

async fn exchange_authenticator_code(
    endpoint: &str,
    code: &str,
    status: &TailnetStatus,
) -> Result<String, String> {
    let client = remote_client(endpoint, status)?;
    let response = client
        .post(format!("{endpoint}{FLEET_PAIR_PATH}"))
        .header(CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)
        .body(
            FleetPairingRequest {
                code: code.to_owned(),
            }
            .encode_to_vec(),
        )
        .send()
        .await
        .map_err(|_| "Tailscale HTTPS link is unavailable. On the remote host, open the app-server tray QR and check its link status. If ready, check the selected HTTPS port and tailnet access rules.".to_owned())?;
    match response.status() {
        reqwest::StatusCode::UNAUTHORIZED => {
            return Err("Authenticator code is invalid or already used.".to_owned());
        }
        reqwest::StatusCode::TOO_MANY_REQUESTS => {
            return Err("Too many failed codes. Wait before retrying.".to_owned());
        }
        reqwest::StatusCode::LOCKED => {
            return Err(
                "Pairing is locked after repeated failed codes. Re-arm pairing from the authenticator QR dialog on the remote host."
                    .to_owned(),
            );
        }
        reqwest::StatusCode::CONFLICT => {
            return Err(
                "The remote app server has too many paired clients. Revoke unused pairings on that host."
                    .to_owned(),
            );
        }
        reqwest::StatusCode::FORBIDDEN => {
            return Err("Hive is disabled on the remote app server.".to_owned());
        }
        reqwest::StatusCode::OK => {}
        _ => return Err("App-server pairing failed.".to_owned()),
    }
    if response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        != Some(PROTOBUF_CONTENT_TYPE)
    {
        return Err("Invalid app-server pairing response.".to_owned());
    }
    let reply = FleetPairingResponse::decode(read_bounded(response).await?.as_slice())
        .map_err(|_| "Invalid app-server pairing response.".to_owned())?;
    if reply.token.len() != 64 || !reply.token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("Invalid app-server pairing response.".to_owned());
    }
    Ok(reply.token)
}

pub(crate) async fn provisioning_uri() -> Result<String, String> {
    let addr = crate::connection::configured_addr()
        .map_err(|_| "Invalid local app-server address.".to_owned())?;
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|_| "Could not initialize local app-server connection.".to_owned())?;
    let token = crate::provider_auth::authenticated_token(&client, addr).await?;
    let response = client
        .get(format!("http://{addr}{FLEET_TOTP_PROVISION_PATH}"))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| "Could not load the authenticator QR code.".to_owned())?;
    if response.status() != reqwest::StatusCode::OK
        || response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            != Some(PROTOBUF_CONTENT_TYPE)
    {
        return Err("Could not load the authenticator QR code.".to_owned());
    }
    let reply = FleetTotpProvisioningResponse::decode(read_bounded(response).await?.as_slice())
        .map_err(|_| "Invalid authenticator QR response.".to_owned())?;
    if reply.otpauth_uri.len() > 300 || !reply.otpauth_uri.starts_with("otpauth://totp/Beale:") {
        return Err("Invalid authenticator QR response.".to_owned());
    }
    Ok(reply.otpauth_uri)
}

fn valid_pairing_status(status: &FleetPairingStatus) -> bool {
    status.tokens.len() <= 256
        && status.tokens.iter().all(|token| {
            uuid::Uuid::parse_str(&token.id).is_ok()
                && valid_text(&token.label, 160)
                && token.created_at_ms >= 0
        })
        && (status.issued_token.is_empty()
            || (status.issued_token.len() == 64
                && status
                    .issued_token
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit())))
}

/// Local operator pairing control on this host's app server (master token):
/// status, re-arm after lockout, authenticator secret rotation, revocation,
/// and labeled token issue for host-to-host registration.
pub(crate) async fn pairing_admin(
    action: FleetPairingAdminAction,
    target: &str,
) -> Result<FleetPairingStatus, String> {
    let (client, base, token) = local_fleet_client().await?;
    let response = client
        .post(format!("{base}{FLEET_PAIRING_ADMIN_PATH}"))
        .bearer_auth(token)
        .header(CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)
        .body(
            FleetPairingAdminRequest {
                action: action as i32,
                target: target.to_owned(),
            }
            .encode_to_vec(),
        )
        .send()
        .await
        .map_err(|_| "Could not reach local pairing controls.".to_owned())?;
    match response.status() {
        reqwest::StatusCode::OK => {}
        reqwest::StatusCode::NOT_FOUND => {
            return Err("The local app server does not support pairing controls.".to_owned());
        }
        reqwest::StatusCode::CONFLICT => {
            return Err("Too many paired clients. Revoke pairings first.".to_owned());
        }
        _ => return Err("Pairing control failed.".to_owned()),
    }
    if response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        != Some(PROTOBUF_CONTENT_TYPE)
    {
        return Err("Invalid pairing control response.".to_owned());
    }
    let status = FleetPairingStatus::decode(read_limited(response, 65_536).await?.as_slice())
        .map_err(|_| "Invalid pairing control response.".to_owned())?;
    if !valid_pairing_status(&status) {
        return Err("Invalid pairing control response.".to_owned());
    }
    Ok(status)
}

async fn probe(server: &mut FleetServer, status: &TailnetStatus) -> Result<(), String> {
    let client = remote_client(&server.endpoint, status)?;
    probe_with(server, &client).await
}

async fn probe_with(server: &mut FleetServer, client: &Client) -> Result<(), String> {
    let response = client
        .get(format!("{}{FLEET_DESCRIPTOR_PATH}", server.endpoint))
        .bearer_auth(&server.token)
        .send()
        .await
        .map_err(|_| "Could not reach app server over Tailscale.".to_owned())?;
    if response.status() == reqwest::StatusCode::UNAUTHORIZED {
        server.condition = "Issue".to_owned();
        return Err("App-server authentication failed.".to_owned());
    }
    if response.status() == reqwest::StatusCode::FORBIDDEN {
        server.condition = "Issue".to_owned();
        return Err("Hive is disabled on the remote app server.".to_owned());
    }
    if response.status() != reqwest::StatusCode::OK
        || response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            != Some(PROTOBUF_CONTENT_TYPE)
    {
        server.condition = "Issue".to_owned();
        return Err("Remote app-server descriptor is unavailable.".to_owned());
    }
    let descriptor = FleetAppServerDescriptor::decode(read_bounded(response).await?.as_slice())
        .map_err(|_| "Remote app-server descriptor is invalid.".to_owned())?;
    if !apply_descriptor(server, descriptor) {
        return Err("Remote app-server contract is incompatible.".to_owned());
    }
    if let Ok(identity) = host_identity(client, &server.endpoint, &server.token).await {
        server.display_name = identity.display_name;
    }
    Ok(())
}

fn valid_descriptor(descriptor: &FleetAppServerDescriptor) -> bool {
    descriptor.service == SERVICE_NAME
        && descriptor.protocol_major == PROTOCOL_MAJOR
        && (descriptor.protocol_major, descriptor.protocol_minor)
            >= (PROTOCOL_MAJOR, PROTOCOL_MINOR)
        && valid_text(&descriptor.host_name, 100)
        && valid_text(&descriptor.os_name, 40)
        && valid_text(&descriptor.os_vendor, 40)
        && FleetCpuArchitecture::try_from(descriptor.cpu_architecture).is_ok()
        && descriptor.resources.as_ref().is_none_or(valid_resources)
}

fn apply_descriptor(server: &mut FleetServer, descriptor: FleetAppServerDescriptor) -> bool {
    if !valid_descriptor(&descriptor) {
        if descriptor.service == SERVICE_NAME && descriptor.protocol_major != 0 {
            server.protocol_major = descriptor.protocol_major;
            server.protocol_minor = descriptor.protocol_minor;
        }
        server.condition = "Incompatible".to_owned();
        return false;
    }
    server.host_name = descriptor.host_name;
    server.os_name = descriptor.os_name;
    server.os_vendor = descriptor.os_vendor;
    server.cpu_architecture = descriptor.cpu_architecture;
    server.protocol_major = descriptor.protocol_major;
    server.protocol_minor = descriptor.protocol_minor;
    server.resources = descriptor.resources;
    server.condition = "Online".to_owned();
    server.condition_detail = "Connected to a compatible app server.".to_owned();
    true
}

fn valid_resources(resources: &FleetSystemResources) -> bool {
    resources.cpu_logical_cores <= 65_536
        && resources.memory_total_bytes <= (1_u64 << 60)
        && resources.memory_available_bytes <= resources.memory_total_bytes
        && resources.disk_total_bytes <= (1_u64 << 60)
        && resources.disk_available_bytes <= resources.disk_total_bytes
}

fn local_os() -> (&'static str, &'static str) {
    match std::env::consts::OS {
        "windows" => ("Windows", "Microsoft"),
        "macos" => ("macOS", "Apple"),
        "linux" => ("Linux", "Linux"),
        _ => ("Other", "Other"),
    }
}

pub(crate) fn local_placeholder() -> FleetServer {
    let (os_name, os_vendor) = local_os();
    let host_name = std::env::var(if cfg!(windows) {
        "COMPUTERNAME"
    } else {
        "HOSTNAME"
    })
    .ok()
    .filter(|name| valid_text(name, 100))
    .unwrap_or_else(|| "Local App Server".to_owned());
    FleetServer {
        id: "local".to_owned(),
        endpoint: String::new(),
        token: String::new(),
        host_name,
        display_name: String::new(),
        os_name: os_name.to_owned(),
        os_vendor: os_vendor.to_owned(),
        cpu_architecture: FleetCpuArchitecture::Unknown as i32,
        protocol_major: 0,
        protocol_minor: 0,
        enabled: true,
        condition: "Checking".to_owned(),
        condition_detail: "Local app-server connection.".to_owned(),
        operator: true,
        resources: None,
    }
}

fn local_endpoint(status: &TailnetStatus) -> Option<String> {
    if status.backend_state != "Running" {
        return None;
    }
    let host = status
        .self_peer
        .dns_name
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if !host.ends_with(".ts.net") || host.split('.').any(|part| part.is_empty()) {
        return None;
    }
    let port = std::env::var("BEALE_V2_FLEET_HTTPS_PORT")
        .ok()
        .map(|value| value.parse::<u16>().ok().filter(|port| *port > 0))
        .unwrap_or(Some(43832))?;
    Some(format!("https://{host}:{port}"))
}

/// An authenticated connection to one host, probed once and reused for every
/// request of a single refresh pass. The token stays inside this module.
#[derive(Clone)]
pub(crate) struct HostConnection {
    client: Client,
    base: String,
    token: String,
}

pub(crate) async fn load() -> Result<FleetSnapshot, String> {
    let sync_error = sync_hive(false).await.err().unwrap_or_default();
    connect().await.map(|mut fleet| {
        fleet.sync_error = sync_error;
        fleet
    })
}

async fn connect() -> Result<FleetSnapshot, String> {
    let saved = read_saved()?;
    let status = tailnet_status().await;
    let mut local = local_placeholder();
    local.display_name = saved.local_display_name;
    if let Ok(Ok(output)) = timeout(
        Duration::from_secs(2),
        Command::new("hostname").kill_on_drop(true).output(),
    )
    .await
    {
        let name = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if valid_text(&name, 100) {
            local.host_name = name;
        }
    }
    if let Ok(status) = &status {
        local.endpoint = local_endpoint(status).unwrap_or_default();
    }
    let local_connection = local_fleet_client()
        .await
        .map(|(client, base, token)| HostConnection {
            client,
            base,
            token,
        });
    let local_probe = match &local_connection {
        Ok(connection) => probe_local(&mut local, connection).await,
        Err(error) => Err(error.clone()),
    };
    if let Err(error) = local_probe {
        if local.condition != "Incompatible" {
            local.condition = "Offline".to_owned();
        }
        local.condition_detail = error;
    }
    let mut servers_to_probe = saved.servers;
    if let Ok(connection) = &local_connection
        && let Ok(roster) =
            hive_peers(&connection.client, &connection.base, &connection.token).await
    {
        merge_roster(&mut servers_to_probe, roster.peers);
    }
    let remote = join_all(servers_to_probe.into_iter().map(|mut server| {
        let status = &status;
        async move {
            if !server.enabled {
                server.condition = "Disabled".to_owned();
                server.condition_detail = "Connection disabled.".to_owned();
                return (server, Err("App server is disabled.".to_owned()));
            }
            let connection = match status {
                Ok(status) => {
                    let probed = match remote_client(&server.endpoint, status) {
                        Ok(client) => probe_with(&mut server, &client).await.map(|()| client),
                        Err(error) => Err(error),
                    };
                    probed.map(|client| HostConnection {
                        client,
                        base: server.endpoint.clone(),
                        token: server.token.clone(),
                    })
                }
                Err(error) => Err(error.clone()),
            };
            if let Err(error) = &connection {
                if !matches!(server.condition.as_str(), "Issue" | "Incompatible") {
                    server.condition = "Offline".to_owned();
                }
                server.condition_detail = error.clone();
            } else if !server.operator {
                server.condition_detail = format!("Connected as a Hive member. {NEEDS_PAIRING}");
            }
            (server, connection)
        }
    }))
    .await;
    let mut servers = Vec::with_capacity(remote.len());
    for (server, _) in remote {
        servers.push(server);
    }
    Ok(FleetSnapshot {
        local,
        servers,
        sync_error: String::new(),
    })
}

async fn probe_local(server: &mut FleetServer, connection: &HostConnection) -> Result<(), String> {
    let response = connection
        .client
        .get(format!("{}{FLEET_DESCRIPTOR_PATH}", connection.base))
        .bearer_auth(&connection.token)
        .send()
        .await
        .map_err(|_| "Could not reach the local app server.".to_owned())?;
    if response.status() != reqwest::StatusCode::OK
        || response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            != Some(PROTOBUF_CONTENT_TYPE)
    {
        return Err("Local app-server descriptor is unavailable.".to_owned());
    }
    let descriptor = FleetAppServerDescriptor::decode(read_bounded(response).await?.as_slice())
        .map_err(|_| "Local app-server descriptor is invalid.".to_owned())?;
    if !apply_descriptor(server, descriptor) {
        return Err("Local app-server contract is incompatible.".to_owned());
    }
    if let Ok(identity) =
        host_identity(&connection.client, &connection.base, &connection.token).await
    {
        server.display_name = identity.display_name;
    }
    Ok(())
}

pub(crate) async fn local_fleet_client() -> Result<(Client, String, String), String> {
    local_fleet_client_with_timeout(Duration::from_secs(5)).await
}

fn require_local_connection(status: crate::ConnectionStatus) -> Result<(), String> {
    use crate::ConnectionStatus;
    match status {
        ConnectionStatus::Connected { .. } => Ok(()),
        ConnectionStatus::Offline => Err("Local app-server did not respond. It may be busy or offline; retry when it is available.".into()),
        ConnectionStatus::Incompatible { version: Some((major, minor)) } => Err(format!(
            "Local app-server protocol v{major}.{minor} is incompatible with Beale v{PROTOCOL_MAJOR}.{PROTOCOL_MINOR}. Update Desktop and app-server together."
        )),
        ConnectionStatus::Incompatible { version: None } => Err("Local app-server returned an invalid health response.".into()),
        ConnectionStatus::InvalidAddress => Err("Invalid local app-server address.".into()),
        ConnectionStatus::Connecting => Err("Local app-server connection is still being checked.".into()),
    }
}

pub(crate) async fn local_fleet_client_with_timeout(
    timeout: Duration,
) -> Result<(Client, String, String), String> {
    let addr = crate::connection::configured_addr()
        .map_err(|_| "Invalid local app-server address.".to_owned())?;
    let client = Client::builder()
        .no_proxy()
        .timeout(timeout)
        .build()
        .map_err(|_| "Could not initialize local app-server connection.".to_owned())?;
    require_local_connection(crate::connection::probe(&client, addr).await)?;
    let token = crate::provider_auth::authenticated_token(&client, addr).await?;
    Ok((client, format!("http://{addr}"), token))
}

async fn hive_peers(client: &Client, base: &str, token: &str) -> Result<PeersResponse, String> {
    let response = client
        .get(format!("{base}{}", hive::PEERS_PATH))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| "Could not read Hive membership.".to_owned())?;
    if response.status() != reqwest::StatusCode::OK {
        return Err("App server does not support Hive membership.".to_owned());
    }
    serde_json::from_slice(&read_limited(response, 65_536).await?)
        .map_err(|_| "Invalid Hive membership response.".to_owned())
}

async fn hive_post<B: Serialize, T: DeserializeOwned>(
    client: &Client,
    base: &str,
    token: &str,
    path: &str,
    body: &B,
) -> Result<T, String> {
    let response = client
        .post(format!("{base}{path}"))
        .bearer_auth(token)
        .json(body)
        .send()
        .await
        .map_err(|_| "Could not update Hive membership.".to_owned())?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(format!(
            "Hive membership update was rejected ({}).",
            response.status().as_u16()
        ));
    }
    serde_json::from_slice(&read_limited(response, 4_096).await?)
        .map_err(|_| "Invalid Hive membership response.".to_owned())
}

async fn hive_register(
    client: &Client,
    base: &str,
    token: &str,
    peer: &Peer,
) -> Result<(), String> {
    let response = client
        .post(format!("{base}{}", hive::PEERS_PATH))
        .bearer_auth(token)
        .json(peer)
        .send()
        .await
        .map_err(|_| "Could not register Hive member.".to_owned())?;
    if response.status() == reqwest::StatusCode::NO_CONTENT {
        Ok(())
    } else {
        Err(format!(
            "Hive member registration was rejected ({}).",
            response.status().as_u16()
        ))
    }
}

async fn hive_remove(
    client: &Client,
    base: &str,
    token: &str,
    host_id: &str,
) -> Result<(), String> {
    if !beale_contracts::valid_id(host_id) {
        return Err("Invalid Hive host identity.".to_owned());
    }
    let response = client
        .delete(format!("{base}{}/{host_id}", hive::PEERS_PATH))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| "Could not remove Hive member.".to_owned())?;
    if response.status() == reqwest::StatusCode::NO_CONTENT {
        Ok(())
    } else {
        Err(format!(
            "Hive member removal was rejected ({}).",
            response.status().as_u16()
        ))
    }
}

async fn host_identity(
    client: &Client,
    base: &str,
    token: &str,
) -> Result<HostIdentityDescriptor, String> {
    let response = client
        .get(format!("{base}{HOST_IDENTITY_PATH}"))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|error| {
            if error.is_timeout() {
                "Hive host did not respond.".to_owned()
            } else {
                "Could not reach Hive host.".to_owned()
            }
        })?;
    if response.status() != reqwest::StatusCode::OK {
        return Err("Hive host identity is unavailable.".to_owned());
    }
    let descriptor: HostIdentityDescriptor =
        serde_json::from_slice(&read_limited(response, 4_096).await?)
            .map_err(|_| "Invalid Hive host identity.".to_owned())?;
    if descriptor.version != HOST_IDENTITY_VERSION
        || !beale_contracts::valid_id(&descriptor.host_id)
    {
        return Err("Invalid Hive host identity.".to_owned());
    }
    if !descriptor.display_name.is_empty() && !valid_text(&descriptor.display_name, 80) {
        return Err("Invalid Hive host display name.".to_owned());
    }
    Ok(descriptor)
}

async fn execution_host_id(client: &Client, base: &str, token: &str) -> Result<String, String> {
    Ok(host_identity(client, base, token).await?.host_id)
}

async fn update_host_name(
    client: &Client,
    base: &str,
    token: &str,
    display_name: &str,
) -> Result<(), String> {
    let response = client
        .put(format!("{base}{HOST_IDENTITY_PATH}"))
        .bearer_auth(token)
        .json(&HostNameUpdate {
            display_name: display_name.to_owned(),
        })
        .send()
        .await
        .map_err(|_| "Could not update the app-server display name.".to_owned())?;
    if response.status() != reqwest::StatusCode::NO_CONTENT {
        return Err("The app server rejected its display name update.".to_owned());
    }
    Ok(())
}

fn server_from_peer(peer: Peer) -> Option<FleetServer> {
    if peer.control_token.len() != 64
        || !peer
            .control_token
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
        || !beale_contracts::valid_id(&peer.host_id)
        || peer.protocol_major != PROTOCOL_MAJOR
    {
        return None;
    }
    let (endpoint, _, _) = normalize_endpoint(&peer.endpoint).ok()?;
    Some(FleetServer {
        id: peer.host_id,
        endpoint,
        token: peer.control_token,
        host_name: "App Server".to_owned(),
        display_name: String::new(),
        os_name: "Other".to_owned(),
        os_vendor: "Other".to_owned(),
        cpu_architecture: FleetCpuArchitecture::Unknown as i32,
        protocol_major: PROTOCOL_MAJOR,
        protocol_minor: PROTOCOL_MINOR,
        enabled: peer.enabled,
        condition: "Checking".to_owned(),
        condition_detail: String::new(),
        operator: false,
        resources: None,
    })
}

fn merge_roster(servers: &mut Vec<FleetServer>, peers: Vec<Peer>) {
    for peer in peers {
        let Some(rostered) = server_from_peer(peer) else {
            continue;
        };
        if let Some(saved) = servers
            .iter_mut()
            .find(|server| server.endpoint == rostered.endpoint)
        {
            // A Desktop pairing is never replaced by the member token.
            if !saved.operator {
                saved.token = rostered.token;
            }
            // Cluster members and container owners use the app-server's Hive ID.
            saved.id = rostered.id;
            saved.enabled = rostered.enabled;
        } else if servers.len() < MAX_CONNECTIONS {
            servers.push(rostered);
        }
    }
}

struct HiveMember {
    id: String,
    endpoint: String,
    token: String,
    client: Client,
    known: HashSet<String>,
}

fn missing_member_pairs(members: &[HiveMember]) -> Vec<(usize, usize)> {
    let mut missing = Vec::new();
    for left in 0..members.len() {
        for right in left + 1..members.len() {
            let a = &members[left];
            let b = &members[right];
            if a.id != b.id && (!a.known.contains(&b.id) || !b.known.contains(&a.id)) {
                missing.push((left, right));
            }
        }
    }
    missing
}

static HIVE_SYNC_LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
static HIVE_LAST_SYNC: AtomicU64 = AtomicU64::new(0);

async fn sync_hive(force: bool) -> Result<(), String> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    if !force && now.saturating_sub(HIVE_LAST_SYNC.load(Ordering::Relaxed)) < 60 {
        return Ok(());
    }
    let lock = HIVE_SYNC_LOCK.get_or_init(|| tokio::sync::Mutex::new(()));
    let _guard = if force {
        lock.lock().await
    } else {
        match lock.try_lock() {
            Ok(guard) => guard,
            Err(_) => return Ok(()),
        }
    };
    let result = sync_hive_now().await;
    if result.is_ok() {
        HIVE_LAST_SYNC.store(now, Ordering::Relaxed);
    }
    result
}

async fn sync_hive_now() -> Result<(), String> {
    let path = preference_path()?;
    let mut saved = read_at(&path)?;
    if !saved.servers.iter().any(|server| server.enabled) {
        return Ok(());
    }
    let status = tailnet_status().await?;
    ensure_local_serve().await?;
    let local_endpoint =
        local_endpoint(&status).ok_or("Local Hive HTTPS endpoint is unavailable.".to_owned())?;
    let (local_client, local_base, local_token) = local_fleet_client().await?;
    let local_id = execution_host_id(&local_client, &local_base, &local_token).await?;
    let mut local_peers = hive_peers(&local_client, &local_base, &local_token)
        .await?
        .peers;
    let mut members = Vec::new();
    let mut saved_changed = false;
    let mut first_error = None;
    for index in 0..saved.servers.len() {
        if !saved.servers[index].enabled {
            continue;
        }
        let other_ids = saved
            .servers
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index)
            .map(|(_, server)| server.id.clone())
            .collect::<HashSet<_>>();
        let outcome: Result<(), String> = async {
            let server = &mut saved.servers[index];
            let previous_token = server.token.clone();
            // Without its own pairing, Desktop follows the local app server's
            // member token as it is rotated.
            if !server.operator
                && let Some(rostered) = local_peers
                    .iter()
                    .find(|peer| peer.endpoint.trim_end_matches('/') == server.endpoint)
                && server.token != rostered.control_token
            {
                server.token = rostered.control_token.clone();
                saved_changed = true;
            }
            let client = remote_client(&server.endpoint, &status)?;
            let mut used_fallback = false;
            let remote_id = match execution_host_id(&client, &server.endpoint, &server.token).await
            {
                Ok(id) => id,
                Err(error) if server.token != previous_token => {
                    server.token = previous_token;
                    saved_changed = true;
                    used_fallback = true;
                    execution_host_id(&client, &server.endpoint, &server.token)
                        .await
                        .map_err(|_| error)?
                }
                Err(error) => return Err(error),
            };
            if remote_id == local_id {
                return Err("A Hive host cannot join itself.".to_owned());
            }
            // App servers resolve cluster members, VM hosts and container
            // hosts by Hive host ID. Save that identity instead of the
            // placeholder chosen before the remote host was first reached.
            if server.id != remote_id
                && uuid::Uuid::parse_str(&remote_id).is_ok()
                && !other_ids.contains(&remote_id)
            {
                server.id = remote_id.clone();
                saved_changed = true;
            }
            let remote_peers = hive_peers(&client, &server.endpoint, &server.token)
                .await?
                .peers;
            let mut known = remote_peers
                .iter()
                .map(|peer| peer.host_id.clone())
                .collect::<HashSet<_>>();
            let local_has_remote = local_peers
                .iter()
                .any(|peer| peer.host_id == remote_id && peer.enabled);
            if used_fallback || !local_has_remote || !known.contains(&local_id) {
                let issued = pairing_admin(FleetPairingAdminAction::IssueToken, &remote_id).await?;
                if issued.issued_token.is_empty() {
                    return Err("Local app server did not issue a Hive host token.".to_owned());
                }
                let joined: JoinResponse = hive_post(
                    &client,
                    &server.endpoint,
                    &server.token,
                    hive::JOIN_PATH,
                    &JoinRequest {
                        peer: Peer {
                            host_id: local_id.clone(),
                            endpoint: local_endpoint.clone(),
                            control_token: issued.issued_token,
                            enabled: true,
                            protocol_major: PROTOCOL_MAJOR,
                        },
                    },
                )
                .await?;
                if joined.control_token.len() != 64
                    || !joined
                        .control_token
                        .bytes()
                        .all(|byte| byte.is_ascii_hexdigit())
                {
                    return Err("Remote app server did not issue a Hive host token.".to_owned());
                }
                // The issued token is the local app server's. Desktop keeps
                // its own pairing when it has one.
                if !server.operator {
                    server.token = joined.control_token.clone();
                    saved_changed = true;
                }
                let registration = Peer {
                    host_id: remote_id.clone(),
                    endpoint: server.endpoint.clone(),
                    control_token: joined.control_token,
                    enabled: true,
                    protocol_major: PROTOCOL_MAJOR,
                };
                hive_register(&local_client, &local_base, &local_token, &registration).await?;
                local_peers.retain(|peer| peer.host_id != remote_id);
                local_peers.push(registration);
                known.insert(local_id.clone());
            }
            members.push(HiveMember {
                id: remote_id,
                endpoint: server.endpoint.clone(),
                token: server.token.clone(),
                client,
                known,
            });
            Ok(())
        }
        .await;
        if let Err(error) = outcome {
            let server = &saved.servers[index];
            let name = if server.display_name.is_empty() {
                &server.host_name
            } else {
                &server.display_name
            };
            first_error.get_or_insert(format!(
                "Hive sync unavailable on saved app server {name}: {error}"
            ));
        }
    }
    if saved_changed {
        write_at(&path, &saved)?;
    }
    for (left, right) in missing_member_pairs(&members) {
        let outcome: Result<(), String> = async {
            let a = &members[left];
            let b = &members[right];
            if !a.known.contains(&b.id) {
                let b_grant: GrantResponse = hive_post(
                    &b.client,
                    &b.endpoint,
                    &b.token,
                    hive::GRANT_PATH,
                    &GrantRequest {
                        host_id: a.id.clone(),
                    },
                )
                .await?;
                hive_register(
                    &a.client,
                    &a.endpoint,
                    &a.token,
                    &Peer {
                        host_id: b.id.clone(),
                        endpoint: b.endpoint.clone(),
                        control_token: b_grant.control_token,
                        enabled: true,
                        protocol_major: PROTOCOL_MAJOR,
                    },
                )
                .await?;
            }
            if !b.known.contains(&a.id) {
                let a_grant: GrantResponse = hive_post(
                    &a.client,
                    &a.endpoint,
                    &a.token,
                    hive::GRANT_PATH,
                    &GrantRequest {
                        host_id: b.id.clone(),
                    },
                )
                .await?;
                hive_register(
                    &b.client,
                    &b.endpoint,
                    &b.token,
                    &Peer {
                        host_id: a.id.clone(),
                        endpoint: a.endpoint.clone(),
                        control_token: a_grant.control_token,
                        enabled: true,
                        protocol_major: PROTOCOL_MAJOR,
                    },
                )
                .await?;
            }
            Ok(())
        }
        .await;
        if let Err(error) = outcome {
            first_error.get_or_insert(error);
        }
    }
    first_error.map_or(Ok(()), Err)
}

pub(crate) async fn fleet_client(host_id: &str) -> Result<(Client, String, String), String> {
    if host_id == "local" {
        return local_fleet_client().await;
    }
    let mut servers = read_saved()?.servers;
    if let Ok((client, base, token)) = local_fleet_client().await
        && let Ok(roster) = hive_peers(&client, &base, &token).await
    {
        merge_roster(&mut servers, roster.peers);
    }
    let mut server = servers
        .into_iter()
        .find(|server| server.id == host_id && server.enabled)
        .ok_or("App server is unavailable.")?;
    let status = tailnet_status().await?;
    if !server.operator {
        return Err(NEEDS_PAIRING.to_owned());
    }
    probe(&mut server, &status).await?;
    let client = remote_client(&server.endpoint, &status)?;
    Ok((client, server.endpoint, server.token))
}

/// Prefer the container-only Hive peer route. A paired operator connection
/// remains available for hosts without a current peer token.
pub(crate) async fn container_sync_client(
    host_id: &str,
) -> Result<(Client, String, String, bool), String> {
    if let Ok((local_client, local_base, local_token)) = local_fleet_client().await
        && let Ok(roster) = hive_peers(&local_client, &local_base, &local_token).await
        && let Some(peer) = roster
            .peers
            .into_iter()
            .find(|peer| peer.host_id == host_id && peer.enabled && !peer.control_token.is_empty())
    {
        let status = tailnet_status().await?;
        let (base, _, _) = normalize_endpoint(&peer.endpoint)?;
        let client = remote_client(&base, &status)?;
        return Ok((client, base, peer.control_token, true));
    }
    fleet_client(host_id)
        .await
        .map(|(client, base, token)| (client, base, token, false))
}

/// Include both Desktop connections and app servers introduced through the
/// local Hive roster. The latter may have only a peer control token.
pub(crate) async fn container_host_ids() -> Result<Vec<String>, String> {
    let mut servers = read_saved()?.servers;
    if let Ok((client, base, token)) = local_fleet_client().await
        && let Ok(roster) = hive_peers(&client, &base, &token).await
    {
        merge_roster(&mut servers, roster.peers);
    }
    let mut ids = servers
        .into_iter()
        .filter(|server| server.enabled)
        .map(|server| server.id)
        .collect::<Vec<_>>();
    ids.sort();
    ids.dedup();
    Ok(ids)
}

async fn fetch_virtual_machines(
    client: &Client,
    base: &str,
    token: &str,
) -> Result<Vec<FleetVirtualMachine>, String> {
    let response = client
        .get(format!("{base}{FLEET_VIRTUAL_MACHINES_PATH}"))
        .bearer_auth(token)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|_| "Could not reach app-server VM inventory.".to_owned())?;
    if !response.status().is_success()
        || response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            != Some(PROTOBUF_CONTENT_TYPE)
    {
        return Err("App-server VM inventory is unavailable.".to_owned());
    }
    let response = FleetVirtualMachinesResponse::decode(read_bounded(response).await?.as_slice())
        .map_err(|_| "Invalid app-server VM inventory.".to_owned())?;
    if response.virtual_machines.len() > 256
        || response.virtual_machines.iter().any(|machine| {
            !valid_machine_identity(machine)
                || !valid_text(&machine.name, 120)
                || !valid_text(&machine.state, 40)
                || !machine.used_for_discovery && !machine.used_for_validation
                || machine.workspace_ids.len() > 128
                || (machine.all_workspaces && !machine.workspace_ids.is_empty())
                || machine
                    .workspace_ids
                    .iter()
                    .any(|id| uuid::Uuid::parse_str(id).is_err())
                || machine.workspace_ids.iter().collect::<HashSet<_>>().len()
                    != machine.workspace_ids.len()
        })
        || response
            .virtual_machines
            .iter()
            .map(|machine| &machine.id)
            .collect::<HashSet<_>>()
            .len()
            != response.virtual_machines.len()
    {
        return Err("Invalid app-server VM inventory.".to_owned());
    }
    Ok(response.virtual_machines)
}

/// Hyper-V machines are identified by VM ID and generation; Tart machines by
/// name, with no generation. One provider per ID prefix.
fn valid_machine_identity(machine: &FleetVirtualMachine) -> bool {
    if let Some(id) = machine.id.strip_prefix("hyper-v:") {
        return uuid::Uuid::parse_str(id).is_ok()
            && machine.provider == "Hyper-V"
            && matches!(machine.generation, 1 | 2);
    }
    machine.id.strip_prefix("tart:").is_some_and(|name| {
        !name.is_empty()
            && name.len() <= 120
            && !name.starts_with(['-', '.'])
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
            && machine.provider == "Tart"
            && machine.generation == 0
    })
}

pub(crate) async fn load_virtual_machines() -> VirtualMachineSnapshot {
    let mut items = Vec::new();
    let mut errors = Vec::new();
    let mut servers = Vec::new();
    match local_fleet_client().await {
        Ok((client, base, token)) => match fetch_virtual_machines(&client, &base, &token).await {
            Ok(machines) => items.extend(machines.into_iter().map(|machine| VirtualMachineItem {
                host_id: "local".to_owned(),
                host_name: "Local App Server".to_owned(),
                machine,
            })),
            Err(error) => errors.push(error),
        },
        Err(error) => errors.push(error),
    }
    match read_saved() {
        Ok(saved) => {
            servers = saved.servers;
            let enabled = servers
                .iter()
                .filter(|server| server.enabled)
                .collect::<Vec<_>>();
            let status = if enabled.is_empty() {
                None
            } else {
                Some(tailnet_status().await)
            };
            let remote = join_all(enabled.into_iter().map(|server| {
                let status = status.as_ref();
                async move {
                    let result = match status {
                        _ if !server.operator => Err(NEEDS_PAIRING.to_owned()),
                        Some(Ok(status)) => {
                            let mut verified = server.clone();
                            match probe(&mut verified, status).await {
                                Ok(()) => match remote_client(&server.endpoint, status) {
                                    Ok(client) => {
                                        fetch_virtual_machines(
                                            &client,
                                            &server.endpoint,
                                            &server.token,
                                        )
                                        .await
                                    }
                                    Err(error) => Err(error),
                                },
                                Err(error) => Err(error),
                            }
                        }
                        Some(Err(error)) => Err(error.clone()),
                        None => Err("Tailscale status is unavailable.".to_owned()),
                    };
                    (server, result)
                }
            }))
            .await;
            for (server, result) in remote {
                match result {
                    Ok(machines) => {
                        items.extend(machines.into_iter().map(|machine| VirtualMachineItem {
                            host_id: server.id.clone(),
                            host_name: if server.display_name.is_empty() {
                                server.host_name.clone()
                            } else {
                                server.display_name.clone()
                            },
                            machine,
                        }))
                    }
                    Err(error) => {
                        let name = if server.display_name.is_empty() {
                            &server.host_name
                        } else {
                            &server.display_name
                        };
                        errors.push(if error == NEEDS_PAIRING {
                            format!("{name}: {NEEDS_PAIRING}")
                        } else {
                            format!("VM inventory unavailable from saved Hive app server {name}.")
                        });
                    }
                }
            }
        }
        Err(error) => errors.push(error),
    }
    items.sort_by(|left, right| {
        left.machine
            .name
            .cmp(&right.machine.name)
            .then(left.host_name.cmp(&right.host_name))
    });
    VirtualMachineSnapshot {
        items,
        servers,
        error: errors.join(" "),
    }
}

pub(crate) async fn mutate_virtual_machine(action: VirtualMachineMutation) -> Result<(), String> {
    let (client, base, token) = fleet_client(&action.host_id).await?;
    let request = FleetSetVirtualMachineSettingsRequest {
        id: action.id,
        enabled: action.enabled,
        all_workspaces: action.all_workspaces,
        workspace_ids: action.workspace_ids,
        used_for_discovery: action.used_for_discovery,
        used_for_validation: action.used_for_validation,
        max_concurrent_agents: Some(action.max_concurrent_agents),
        guest_username: action.guest_username,
        guest_password: action.guest_password,
    };
    let response = client
        .post(format!("{base}{FLEET_VIRTUAL_MACHINE_SETTINGS_PATH}"))
        .bearer_auth(token)
        .header(CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)
        .timeout(Duration::from_secs(15))
        .body(request.encode_to_vec())
        .send()
        .await
        .map_err(|_| "Could not reach app-server VM settings.".to_owned())?;
    match response.status() {
        reqwest::StatusCode::NO_CONTENT => Ok(()),
        reqwest::StatusCode::BAD_REQUEST => {
            Err("The app server rejected the VM settings.".to_owned())
        }
        reqwest::StatusCode::NOT_FOUND => Err("Virtual machine is no longer available.".to_owned()),
        reqwest::StatusCode::FORBIDDEN => {
            Err("Hive is disabled on the selected app server.".to_owned())
        }
        _ => Err("Could not update app-server VM settings.".to_owned()),
    }
}

pub(crate) async fn mutate(action: Mutation) -> Result<MutationResult, String> {
    let path = preference_path()?;
    let mut saved = read_at(&path)?;
    match action {
        Mutation::Connect {
            endpoint,
            code,
            display_name,
        } => {
            let (endpoint, _, _) = normalize_endpoint(&endpoint)?;
            if code.len() != 6
                || !code.bytes().all(|byte| byte.is_ascii_digit())
                || (!display_name.is_empty() && !valid_text(&display_name, 80))
            {
                return Err(
                    "Enter a six-digit authenticator code and a valid display name.".to_owned(),
                );
            }
            if saved.servers.len() >= MAX_CONNECTIONS
                && !saved
                    .servers
                    .iter()
                    .any(|server| server.endpoint == endpoint)
            {
                return Err("Hive app-server limit reached.".to_owned());
            }
            let status = tailnet_status().await?;
            let token = exchange_authenticator_code(&endpoint, &code, &status).await?;
            let mut server = FleetServer {
                id: saved
                    .servers
                    .iter()
                    .find(|server| server.endpoint == endpoint)
                    .map_or_else(
                        || uuid::Uuid::new_v4().to_string(),
                        |server| server.id.clone(),
                    ),
                endpoint,
                token,
                host_name: "App Server".to_owned(),
                display_name,
                os_name: "Other".to_owned(),
                os_vendor: "Other".to_owned(),
                cpu_architecture: FleetCpuArchitecture::Unknown as i32,
                protocol_major: PROTOCOL_MAJOR,
                protocol_minor: PROTOCOL_MINOR,
                enabled: true,
                condition: "Checking".to_owned(),
                condition_detail: String::new(),
                operator: true,
                resources: None,
            };
            let requested_name = server.display_name.clone();
            probe(&mut server, &status).await?;
            if !requested_name.is_empty() {
                let client = remote_client(&server.endpoint, &status)?;
                update_host_name(&client, &server.endpoint, &server.token, &requested_name).await?;
                server.display_name = requested_name;
            }
            if let Some(existing) = saved.servers.iter_mut().find(|entry| entry.id == server.id) {
                if server.display_name.is_empty() {
                    server.display_name = existing.display_name.clone();
                }
                *existing = server.clone();
            } else {
                saved.servers.push(server.clone());
            }
            write_at(&path, &saved)?;
            if let Err(error) = sync_hive(true).await {
                server.condition_detail =
                    format!("Connected; Hive membership sync pending: {error}");
            }
            Ok(MutationResult::Saved(Box::new(server)))
        }
        Mutation::Update {
            id,
            enabled,
            display_name,
        } => {
            if !display_name.is_empty() && !valid_text(&display_name, 80) {
                return Err("Invalid display name.".to_owned());
            }
            if saved
                .servers
                .iter()
                .find(|server| server.id == id)
                .is_none_or(|server| server.display_name != display_name)
            {
                let (client, base, token) = fleet_client(&id).await?;
                update_host_name(&client, &base, &token, &display_name).await?;
            }
            let (client, base, token) = local_fleet_client().await?;
            let roster = hive_peers(&client, &base, &token).await?;
            let saved_endpoint = saved
                .servers
                .iter()
                .find(|server| server.id == id)
                .map(|server| server.endpoint.as_str());
            let mut peer = roster.peers.into_iter().find(|peer| {
                peer.host_id == id
                    || saved_endpoint
                        .is_some_and(|endpoint| peer.endpoint.trim_end_matches('/') == endpoint)
            });
            if let Some(peer) = &mut peer
                && peer.enabled != enabled
            {
                peer.enabled = enabled;
                hive_register(&client, &base, &token, peer).await?;
            }
            if saved.servers.iter().all(|server| server.id != id) {
                let peer = peer.ok_or("App server was not found.")?;
                saved
                    .servers
                    .push(server_from_peer(peer).ok_or("Invalid Hive member.")?);
            }
            let server = saved
                .servers
                .iter_mut()
                .find(|server| server.id == id)
                .ok_or("App server was not found.")?;
            server.enabled = enabled;
            server.display_name = display_name;
            server.condition = if enabled { "Checking" } else { "Disabled" }.to_owned();
            server.condition_detail = if enabled {
                "Checking connection."
            } else {
                "Connection disabled."
            }
            .to_owned();
            let updated = server.clone();
            write_at(&path, &saved)?;
            Ok(MutationResult::Saved(Box::new(updated)))
        }
        Mutation::Remove { id } => {
            if let Ok((client, base, token)) = local_fleet_client().await {
                let roster = hive_peers(&client, &base, &token).await?;
                let saved_endpoint = saved
                    .servers
                    .iter()
                    .find(|server| server.id == id)
                    .map(|server| server.endpoint.as_str());
                if let Some(peer) = roster.peers.into_iter().find(|peer| {
                    peer.host_id == id
                        || saved_endpoint
                            .is_some_and(|endpoint| peer.endpoint.trim_end_matches('/') == endpoint)
                }) {
                    let local_id = execution_host_id(&client, &base, &token).await?;
                    let status = tailnet_status().await?;
                    let remote = remote_client(&peer.endpoint, &status)?;
                    hive_remove(
                        &remote,
                        peer.endpoint.trim_end_matches('/'),
                        &peer.control_token,
                        &local_id,
                    )
                    .await?;
                    hive_remove(&client, &base, &token, &peer.host_id).await?;
                    saved.servers.retain(|server| server.id != id);
                    write_at(&path, &saved)?;
                    return Ok(MutationResult::Removed(id));
                }
            }
            let before = saved.servers.len();
            saved.servers.retain(|server| server.id != id);
            if saved.servers.len() == before {
                return Err("App server was not found.".to_owned());
            }
            write_at(&path, &saved)?;
            Ok(MutationResult::Removed(id))
        }
        Mutation::UpdateLocalName { display_name } => {
            if !display_name.is_empty() && !valid_text(&display_name, 80) {
                return Err("Invalid display name.".to_owned());
            }
            let (client, base, token) = local_fleet_client().await?;
            update_host_name(&client, &base, &token, &display_name).await?;
            saved.local_display_name = display_name.clone();
            write_at(&path, &saved)?;
            Ok(MutationResult::LocalName(display_name))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn slow_health_is_reported_as_unresponsive_not_wrong_protocol() {
        let app = axum::Router::new().route(
            beale_contracts::HEALTH_PATH,
            axum::routing::get(|| async { std::future::pending::<&'static str>().await }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_millis(50))
            .build()
            .unwrap();
        let status = crate::connection::probe(&client, addr).await;
        assert_eq!(status, crate::ConnectionStatus::Offline);
        let message = require_local_connection(status).unwrap_err();
        assert!(message.contains("did not respond"));
        assert!(!message.contains("protocol"));
        server.abort();
    }

    #[test]
    fn local_health_errors_distinguish_invalid_responses_and_version_mismatch() {
        use crate::ConnectionStatus;
        assert!(
            require_local_connection(ConnectionStatus::Connected {
                major: PROTOCOL_MAJOR,
                minor: PROTOCOL_MINOR
            })
            .is_ok()
        );
        let error = require_local_connection(ConnectionStatus::Incompatible {
            version: Some((PROTOCOL_MAJOR, PROTOCOL_MINOR - 1)),
        })
        .unwrap_err();
        assert!(error.contains(&format!("v{PROTOCOL_MAJOR}.{}", PROTOCOL_MINOR - 1)));
        assert!(error.contains("Update Desktop and app-server together"));
        assert_eq!(
            require_local_connection(ConnectionStatus::Incompatible { version: None }).unwrap_err(),
            "Local app-server returned an invalid health response."
        );
    }

    #[test]
    fn endpoint_requires_tailscale_https_origin() {
        assert!(normalize_endpoint("https://node.example.ts.net:43832").is_ok());
        for value in [
            "http://node.example.ts.net",
            "https://example.test",
            "https://node.example.ts.net/path",
            "https://user@node.example.ts.net",
            "https://node.example.ts.net?q=1",
        ] {
            assert!(normalize_endpoint(value).is_err(), "{value}");
        }
    }

    #[test]
    fn peer_check_rejects_other_tailnets_and_missing_peers() {
        let status: TailnetStatus = serde_json::from_str(r#"{"BackendState":"Running","Self":{"DNSName":"local.example.ts.net."},"Peer":{"one":{"DNSName":"remote.example.ts.net.","Online":true,"TailscaleIPs":["192.0.2.10"]}}}"#).unwrap();
        assert_eq!(
            peer_ip(&status, "remote.example.ts.net")
                .unwrap()
                .to_string(),
            "192.0.2.10"
        );
        assert!(peer_ip(&status, "remote.other.ts.net").is_err());
        assert!(peer_ip(&status, "missing.example.ts.net").is_err());
    }

    #[test]
    fn peer_check_allows_a_stale_offline_flag_for_the_https_probe() {
        let status: TailnetStatus = serde_json::from_str(r#"{"BackendState":"Running","Self":{"DNSName":"local.example.ts.net."},"Peer":{"one":{"DNSName":"remote.example.ts.net.","Online":false,"TailscaleIPs":["192.0.2.10"]}}}"#).unwrap();
        assert_eq!(
            peer_ip(&status, "remote.example.ts.net")
                .unwrap()
                .to_string(),
            "192.0.2.10"
        );
    }

    #[test]
    fn import_lists_only_valid_tailnet_peers_and_keeps_otp_endpoint_bounded() {
        let status: TailnetStatus = serde_json::from_str(
            r#"{"BackendState":"Running","Self":{"DNSName":"local.example.ts.net."},"Peer":{"one":{"DNSName":"online.example.ts.net.","HostName":"Example workstation","OS":"windows","Online":true},"two":{"DNSName":"offline.example.ts.net.","HostName":"Example server","OS":"linux","Online":false},"three":{"DNSName":"other.other.ts.net.","HostName":"Other network","Online":true}}}"#,
        )
        .unwrap();
        let devices = devices_from_status(&status).unwrap();
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].host_name, "Example workstation");
        assert_eq!(devices[0].os_name, "Windows");
        assert!(devices[0].online);
        assert!(!devices[1].online);
        assert_eq!(
            imported_endpoint(&devices[0], "43832").unwrap(),
            "https://online.example.ts.net:43832"
        );
        assert!(imported_endpoint(&devices[0], "0").is_err());
        let stopped: TailnetStatus = serde_json::from_str(
            r#"{"BackendState":"Stopped","Self":{"DNSName":"local.example.ts.net."}}"#,
        )
        .unwrap();
        assert!(devices_from_status(&stopped).is_err());
    }

    #[test]
    fn host_roster_merges_without_duplicate_cards_and_preserves_local_names() {
        let first = Peer {
            host_id: uuid::Uuid::new_v4().to_string(),
            endpoint: "https://one.example.ts.net:43832".to_owned(),
            control_token: "a".repeat(64),
            enabled: true,
            protocol_major: PROTOCOL_MAJOR,
        };
        let mut saved = server_from_peer(first.clone()).unwrap();
        let first_id = first.host_id.clone();
        saved.id = uuid::Uuid::new_v4().to_string();
        saved.display_name = "Example workstation".to_owned();
        let mut servers = vec![saved];
        merge_roster(
            &mut servers,
            vec![Peer {
                control_token: "b".repeat(64),
                enabled: false,
                ..first
            }],
        );
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0].id, first_id);
        assert_eq!(servers[0].display_name, "Example workstation");
        assert_eq!(servers[0].token, "b".repeat(64));
        assert!(!servers[0].enabled);
        merge_roster(
            &mut servers,
            vec![Peer {
                host_id: uuid::Uuid::new_v4().to_string(),
                endpoint: "https://two.example.ts.net:43832/".to_owned(),
                control_token: "c".repeat(64),
                enabled: true,
                protocol_major: PROTOCOL_MAJOR,
            }],
        );
        assert_eq!(servers.len(), 2);
        assert_eq!(servers[1].endpoint, "https://two.example.ts.net:43832");
        // A server known only from the roster holds the member token.
        assert!(!servers[1].operator);
        // Desktop's own pairing survives rotation of the member token, and a
        // file saved before pairings were kept loads as a member.
        servers[0].operator = true;
        servers[0].token = "d".repeat(64);
        let endpoint = format!("{}/", servers[0].endpoint);
        merge_roster(
            &mut servers,
            vec![Peer {
                host_id: uuid::Uuid::new_v4().to_string(),
                endpoint,
                control_token: "e".repeat(64),
                enabled: true,
                protocol_major: PROTOCOL_MAJOR,
            }],
        );
        assert_eq!(servers[0].token, "d".repeat(64));
        assert!(servers[0].enabled);
        let mut old = serde_json::to_value(&servers[0]).unwrap();
        old.as_object_mut().unwrap().remove("operator");
        assert!(!serde_json::from_value::<FleetServer>(old).unwrap().operator);
    }

    #[test]
    fn vm_inventory_accepts_hyper_v_and_tart_identities_only() {
        let machine = |id: &str, provider: &str, generation: u32| FleetVirtualMachine {
            id: id.to_owned(),
            provider: provider.to_owned(),
            generation,
            ..Default::default()
        };
        let hyper_v = format!("hyper-v:{}", uuid::Uuid::new_v4());
        assert!(valid_machine_identity(&machine(&hyper_v, "Hyper-V", 2)));
        assert!(valid_machine_identity(&machine(
            "tart:example-vm",
            "Tart",
            0
        )));
        assert!(!valid_machine_identity(&machine(&hyper_v, "Tart", 2)));
        assert!(!valid_machine_identity(&machine(&hyper_v, "Hyper-V", 0)));
        assert!(!valid_machine_identity(&machine(
            "tart:-example",
            "Tart",
            0
        )));
        assert!(!valid_machine_identity(&machine(
            "tart:example vm",
            "Tart",
            0
        )));
        assert!(!valid_machine_identity(&machine(
            "tart:example-vm",
            "Hyper-V",
            0
        )));
        assert!(!valid_machine_identity(&machine(
            "other:example",
            "Other",
            0
        )));
    }

    #[test]
    fn three_host_join_introduces_the_two_remote_members_once() {
        let member = |id: &str, known: &[&str]| HiveMember {
            id: id.to_owned(),
            endpoint: format!("https://{id}.example.ts.net:43832"),
            token: "a".repeat(64),
            client: Client::new(),
            known: known.iter().map(|id| (*id).to_owned()).collect(),
        };
        let members = vec![member("one", &["local"]), member("two", &["local"])];
        assert_eq!(missing_member_pairs(&members), vec![(0, 1)]);
        let members = vec![
            member("one", &["local", "two"]),
            member("two", &["local", "one"]),
        ];
        assert!(missing_member_pairs(&members).is_empty());
        let members = vec![member("one", &["local", "two"]), member("two", &["local"])];
        assert_eq!(missing_member_pairs(&members), vec![(0, 1)]);
    }

    #[test]
    fn serve_setup_preserves_existing_port_and_recognizes_own_proxy() {
        let host = "node.example.ts.net";
        let target = "http://127.0.0.1:43831";
        assert_eq!(
            serve_status(&serde_json::json!({}), host, 43832, target).unwrap(),
            ServeStatus::Missing
        );
        let own = serde_json::json!({
            "TCP": {"43832": {"HTTPS": true}},
            "Web": {"node.example.ts.net:43832": {"Handlers": {"/": {"Proxy": target}}}}
        });
        assert_eq!(
            serve_status(&own, host, 43832, target).unwrap(),
            ServeStatus::Current
        );
        assert_eq!(
            serve_status(&own, host, 43832, "http://127.0.0.1:49999").unwrap(),
            ServeStatus::StaleLoopback("127.0.0.1:43831".parse().unwrap())
        );
        let other = serde_json::json!({"TCP": {"43832": {"HTTPS": true}}});
        assert!(serve_status(&other, host, 43832, target).is_err());
        let extra_path = serde_json::json!({
            "TCP": {"43832": {"HTTPS": true}},
            "Web": {"node.example.ts.net:43832": {"Handlers": {
                "/": {"Proxy": "http://127.0.0.1:49999"},
                "/other": {"Proxy": "http://127.0.0.1:50000"}
            }}}
        });
        assert!(serve_status(&extra_path, host, 43832, target).is_err());
        let extra_host = serde_json::json!({
            "TCP": {"43832": {"HTTPS": true}},
            "Web": {
                "node.example.ts.net:43832": {"Handlers": {"/": {"Proxy": "http://127.0.0.1:49999"}}},
                "other.example.ts.net:43832": {"Handlers": {"/": {"Proxy": "http://127.0.0.1:50000"}}}
            }
        });
        assert!(serve_status(&extra_host, host, 43832, target).is_err());
        let remote = serde_json::json!({
            "TCP": {"43832": {"HTTPS": true}},
            "Web": {"node.example.ts.net:43832": {"Handlers": {
                "/": {"Proxy": "http://192.0.2.10:49999"}
            }}}
        });
        assert!(serve_status(&remote, host, 43832, target).is_err());
    }

    #[tokio::test]
    async fn stale_serve_mapping_requires_unreachable_listener() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        assert!(!stale_listener_unreachable(addr).await);
        drop(listener);
        assert!(stale_listener_unreachable(addr).await);
    }

    #[test]
    fn saved_connections_keep_multiple_servers_and_tokens_local() {
        let root =
            std::env::temp_dir().join(format!("beale-fleet-example-{}", uuid::Uuid::new_v4()));
        let path = root.join("fleet.json");
        let server = FleetServer {
            id: uuid::Uuid::new_v4().to_string(),
            endpoint: "https://one.example.ts.net:43832".to_owned(),
            token: "a".repeat(64),
            host_name: "example-one".to_owned(),
            display_name: String::new(),
            os_name: "Linux".to_owned(),
            os_vendor: "Linux".to_owned(),
            cpu_architecture: FleetCpuArchitecture::Amd64 as i32,
            protocol_major: PROTOCOL_MAJOR,
            protocol_minor: PROTOCOL_MINOR,
            enabled: true,
            operator: true,
            condition: "Online".to_owned(),
            condition_detail: "Connected".to_owned(),
            resources: Some(FleetSystemResources {
                cpu_logical_cores: 8,
                memory_total_bytes: 32 * 1024 * 1024 * 1024,
                memory_available_bytes: 16 * 1024 * 1024 * 1024,
                disk_total_bytes: 512 * 1024 * 1024 * 1024,
                disk_available_bytes: 256 * 1024 * 1024 * 1024,
            }),
        };
        let mut second = server.clone();
        second.id = uuid::Uuid::new_v4().to_string();
        second.endpoint = "https://two.example.ts.net:43832".to_owned();
        second.display_name = "Lab server".to_owned();
        second.protocol_minor = PROTOCOL_MINOR.saturating_sub(1);
        write_at(
            &path,
            &SavedConnections {
                version: 1,
                local_display_name: "My desktop".to_owned(),
                servers: vec![server, second],
            },
        )
        .unwrap();
        let saved = read_at(&path).unwrap();
        assert_eq!(saved.servers.len(), 2);
        assert_eq!(saved.local_display_name, "My desktop");
        assert_eq!(saved.servers[1].display_name, "Lab server");
        assert_eq!(saved.servers[0].condition, "Checking");
        assert!(saved.servers[0].resources.is_none());
        assert_eq!(
            saved.servers[0].cpu_architecture,
            FleetCpuArchitecture::Unknown as i32
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn pairing_status_rejects_malformed_tokens_and_ids() {
        let mut status = FleetPairingStatus {
            locked: false,
            consecutive_failures: 0,
            failure_limit: 10,
            tokens: vec![beale_contracts::v1::FleetPairedToken {
                id: uuid::Uuid::nil().to_string(),
                label: "peer:host-example".to_owned(),
                created_at_ms: 1,
            }],
            issued_token: "a".repeat(64),
        };
        assert!(valid_pairing_status(&status));
        status.issued_token = "not-a-token".to_owned();
        assert!(!valid_pairing_status(&status));
        status.issued_token.clear();
        status.tokens[0].id = "token-example".to_owned();
        assert!(!valid_pairing_status(&status));
    }

    #[test]
    fn resource_bounds_reject_impossible_remote_figures() {
        let mut resources = FleetSystemResources {
            cpu_logical_cores: 8,
            memory_total_bytes: 32 * 1024 * 1024 * 1024,
            memory_available_bytes: 16 * 1024 * 1024 * 1024,
            disk_total_bytes: 512 * 1024 * 1024 * 1024,
            disk_available_bytes: 256 * 1024 * 1024 * 1024,
        };
        assert!(valid_resources(&resources));
        resources.memory_available_bytes = resources.memory_total_bytes + 1;
        assert!(!valid_resources(&resources));
        resources.memory_available_bytes = 0;
        resources.disk_available_bytes = resources.disk_total_bytes + 1;
        assert!(!valid_resources(&resources));
    }

    #[test]
    fn descriptor_rejects_old_protocol_and_invalid_resources() {
        let mut descriptor = FleetAppServerDescriptor {
            service: SERVICE_NAME.to_owned(),
            host_name: "example-server".to_owned(),
            os_name: "Linux".to_owned(),
            os_vendor: "Linux".to_owned(),
            cpu_architecture: FleetCpuArchitecture::Amd64 as i32,
            protocol_major: PROTOCOL_MAJOR,
            protocol_minor: PROTOCOL_MINOR,
            resources: Some(FleetSystemResources {
                cpu_logical_cores: 8,
                memory_total_bytes: 32 * 1024 * 1024 * 1024,
                memory_available_bytes: 16 * 1024 * 1024 * 1024,
                disk_total_bytes: 512 * 1024 * 1024 * 1024,
                disk_available_bytes: 256 * 1024 * 1024 * 1024,
            }),
        };
        assert!(valid_descriptor(&descriptor));
        descriptor.cpu_architecture = 99;
        assert!(!valid_descriptor(&descriptor));
        descriptor.cpu_architecture = FleetCpuArchitecture::Arm64 as i32;
        assert!(valid_descriptor(&descriptor));
        let mut server = local_placeholder();
        assert!(apply_descriptor(&mut server, descriptor.clone()));
        descriptor.protocol_major -= 1;
        assert!(!valid_descriptor(&descriptor));
        assert!(!apply_descriptor(&mut server, descriptor.clone()));
        assert_eq!(server.condition, "Incompatible");
        assert_eq!(server.protocol_major, descriptor.protocol_major);
        assert_eq!(server.protocol_minor, descriptor.protocol_minor);
        descriptor.protocol_major = PROTOCOL_MAJOR;
        descriptor.resources.as_mut().unwrap().cpu_logical_cores = 65_537;
        assert!(!valid_descriptor(&descriptor));
        descriptor.resources.as_mut().unwrap().cpu_logical_cores = 8;
    }
}
