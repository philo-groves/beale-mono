use crate::{BrowserSettings, FleetStore, ManualBrowserRow, VirtualMachineSettings};
use axum::{
    Router,
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode, header},
    routing::{get, post},
};
use beale_contracts::{
    FLEET_BROWSER_PREFERRED_PATH, FLEET_BROWSER_REMOVE_PATH, FLEET_BROWSER_SETTINGS_PATH,
    FLEET_BROWSERS_PATH, FLEET_DESCRIPTOR_PATH, FLEET_PAIR_PATH, FLEET_PAIRING_ADMIN_PATH,
    FLEET_RESEARCH_TOOL_SETTINGS_PATH, FLEET_RESEARCH_TOOLS_PATH, FLEET_TOTP_PROVISION_PATH,
    FLEET_VIRTUAL_MACHINE_SETTINGS_PATH, FLEET_VIRTUAL_MACHINES_PATH, PROTOBUF_CONTENT_TYPE,
    PROTOCOL_MAJOR, PROTOCOL_MINOR, SERVICE_NAME,
    v1::{
        FleetAddBrowserRequest, FleetAppServerDescriptor, FleetBrowsersResponse, FleetPairedToken,
        FleetPairingAdminAction, FleetPairingAdminRequest, FleetPairingRequest,
        FleetPairingResponse, FleetPairingStatus, FleetRemoveBrowserRequest,
        FleetResearchToolsResponse, FleetSetBrowserSettingsRequest,
        FleetSetPreferredBrowserRequest, FleetSetResearchToolSettingsRequest,
        FleetSetVirtualMachineSettingsRequest, FleetTotpProvisioningResponse, FleetVirtualMachine,
        FleetVirtualMachinesResponse,
    },
};
use beale_providers::{CredentialStore, VmGuestCredential};
use beale_storage::{
    HostDatabase,
    fleet_pairing::{FleetPairingStore, PAIRED_CLIENT_LABEL, PairingGuard},
};
use prost::Message;
use ring::{
    hmac,
    rand::{SecureRandom, SystemRandom},
};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{process::Command, time::timeout};

/// Consecutive failed pairing codes after which pairing stays locked until the
/// local operator re-arms it or rotates the authenticator secret.
pub(crate) const PAIRING_FAILURE_LIMIT: u32 = 10;

#[derive(Clone)]
struct HttpState {
    token: String,
    db: HostDatabase,
    data_root: PathBuf,
    attempts: Arc<Mutex<Attempts>>,
}

/// In-memory backoff between attempts. The failure count, lockout, and
/// redeemed steps persist in [`PairingGuard`] so a restart does not reset them.
#[derive(Default)]
struct Attempts {
    retry_after: Option<Instant>,
}

impl Attempts {
    fn redeem(
        &mut self,
        guard: &mut PairingGuard,
        secret: &[u8],
        candidate: &str,
        now: Instant,
        unix_seconds: u64,
    ) -> Result<(), StatusCode> {
        if guard.locked {
            return Err(StatusCode::LOCKED);
        }
        if self.retry_after.is_some_and(|until| now < until) {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        let step = unix_seconds / 30;
        let window = step.saturating_sub(1)..=step.saturating_add(1);
        guard.used_steps.retain(|used| window.contains(used));
        let well_formed =
            candidate.len() == 6 && candidate.bytes().all(|byte| byte.is_ascii_digit());
        // Each step in the window is redeemable once; using a later step does
        // not invalidate an earlier unused one.
        let matched = window
            .filter(|counter| !guard.used_steps.contains(counter))
            .find(|counter| {
                well_formed
                    && totp(secret, *counter).is_some_and(|expected| {
                        expected
                            .as_bytes()
                            .iter()
                            .zip(candidate.as_bytes())
                            .fold(0_u8, |difference, (left, right)| {
                                difference | (left ^ right)
                            })
                            == 0
                    })
            });
        if let Some(counter) = matched {
            guard.used_steps.push(counter);
            guard.failures = 0;
            self.retry_after = None;
            return Ok(());
        }
        guard.failures = guard.failures.saturating_add(1);
        let seconds = 1_u64 << guard.failures.saturating_sub(1).min(6);
        self.retry_after = Some(now + Duration::from_secs(seconds));
        if guard.failures >= PAIRING_FAILURE_LIMIT {
            guard.locked = true;
            return Err(StatusCode::LOCKED);
        }
        Err(StatusCode::UNAUTHORIZED)
    }
}

pub(crate) fn random_hex_token() -> Result<String, StatusCode> {
    let mut bytes = [0_u8; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub(crate) fn unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}

fn totp(secret: &[u8], counter: u64) -> Option<String> {
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, secret);
    let tag = hmac::sign(&key, &counter.to_be_bytes());
    let bytes = tag.as_ref();
    let offset = usize::from(bytes.last()? & 0x0f);
    let chunk: [u8; 4] = bytes.get(offset..offset + 4)?.try_into().ok()?;
    let value = u32::from_be_bytes(chunk) & 0x7fff_ffff;
    Some(format!("{:06}", value % 1_000_000))
}

fn base32(secret: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut output = String::new();
    let mut bits = 0_u32;
    let mut count = 0_u8;
    for byte in secret {
        bits = (bits << 8) | u32::from(*byte);
        count += 8;
        while count >= 5 {
            count -= 5;
            output.push(char::from(ALPHABET[((bits >> count) & 31) as usize]));
        }
    }
    if count > 0 {
        output.push(char::from(ALPHABET[((bits << (5 - count)) & 31) as usize]));
    }
    output
}

pub fn router(token: String, db: HostDatabase, data_root: PathBuf) -> Router {
    router_with_backend(
        token,
        db,
        data_root,
        Arc::new(crate::worker_host::UnavailableBackend),
    )
}
pub fn router_with_backend(
    token: String,
    db: HostDatabase,
    data_root: PathBuf,
    backend: Arc<dyn crate::worker_host::HostExecutionBackend>,
) -> Router {
    let containers = crate::docker::router(token.clone(), db.clone());
    let hive = crate::hive_http::router(token.clone(), db.clone());
    let executions =
        crate::worker_host::router(token.clone(), db.clone(), data_root.clone(), backend);
    Router::new()
        .route(FLEET_DESCRIPTOR_PATH, get(descriptor))
        .route(FLEET_TOTP_PROVISION_PATH, get(provision))
        .route(FLEET_PAIR_PATH, post(pair))
        .route(FLEET_PAIRING_ADMIN_PATH, post(pairing_admin))
        .route(FLEET_BROWSERS_PATH, get(list_browsers).post(add_browser))
        .route(FLEET_BROWSER_REMOVE_PATH, post(remove_browser))
        .route(FLEET_BROWSER_SETTINGS_PATH, post(set_browser_settings))
        .route(FLEET_BROWSER_PREFERRED_PATH, post(set_preferred_browser))
        .route(FLEET_VIRTUAL_MACHINES_PATH, get(list_virtual_machines))
        .route(FLEET_RESEARCH_TOOLS_PATH, get(list_research_tools))
        .route(
            FLEET_RESEARCH_TOOL_SETTINGS_PATH,
            post(set_research_tool_settings),
        )
        .route(
            FLEET_VIRTUAL_MACHINE_SETTINGS_PATH,
            post(set_virtual_machine_settings),
        )
        .layer(DefaultBodyLimit::max(4_096))
        .with_state(HttpState {
            token,
            db,
            data_root,
            attempts: Arc::new(Mutex::new(Attempts::default())),
        })
        .merge(executions)
        .merge(containers)
        .merge(hive)
}

/// Fleet control routes accept the master token or a paired-peer token.
fn require_fleet_access(state: &HttpState, headers: &HeaderMap) -> Result<(), StatusCode> {
    if !fleet_authorized(headers, &state.token, &state.db) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(())
}

fn protobuf_request(headers: &HeaderMap) -> Result<(), StatusCode> {
    if headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        != Some(PROTOBUF_CONTENT_TYPE)
    {
        return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
    Ok(())
}

async fn list_research_tools(
    State(state): State<HttpState>,
    headers: HeaderMap,
) -> Result<([(header::HeaderName, &'static str); 1], Vec<u8>), StatusCode> {
    require_fleet_access(&state, &headers)?;
    let tools =
        crate::research_tools::catalog(|id| state.db.research_tool_settings(id).map_err(|_| ()))
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok((
        [(header::CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)],
        FleetResearchToolsResponse { tools }.encode_to_vec(),
    ))
}

async fn set_research_tool_settings(
    State(state): State<HttpState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, StatusCode> {
    require_fleet_access(&state, &headers)?;
    protobuf_request(&headers)?;
    let request =
        FleetSetResearchToolSettingsRequest::decode(body).map_err(|_| StatusCode::BAD_REQUEST)?;
    if !crate::research_tools::contains(&request.id)
        || beale_contracts::v1::ResearchToolPreference::try_from(request.preference).is_err()
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    state
        .db
        .set_research_tool_settings(&request.id, request.preference)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_browsers(
    State(state): State<HttpState>,
    headers: HeaderMap,
) -> Result<([(header::HeaderName, &'static str); 2], Vec<u8>), StatusCode> {
    require_fleet_access(&state, &headers)?;
    let manual = state
        .db
        .manual_browsers()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut browsers = crate::browsers::inventory(&manual);
    for browser in &mut browsers {
        let settings = state
            .db
            .browser_settings(&browser.id)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        browser.enabled = settings.enabled;
        browser.all_workspaces = settings.all_workspaces;
        browser.workspace_ids = settings.workspace_ids;
    }
    let saved = state
        .db
        .preferred_browser_id()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let preferred = crate::browsers::preferred_id(&browsers, &manual, saved.as_deref());
    for browser in &mut browsers {
        browser.preferred = preferred.as_deref() == Some(browser.id.as_str());
    }
    let response = FleetBrowsersResponse { browsers };
    Ok((
        [
            (header::CONTENT_TYPE, PROTOBUF_CONTENT_TYPE),
            (header::CACHE_CONTROL, "no-store"),
        ],
        response.encode_to_vec(),
    ))
}

async fn list_virtual_machines(
    State(state): State<HttpState>,
    headers: HeaderMap,
) -> Result<([(header::HeaderName, &'static str); 2], Vec<u8>), StatusCode> {
    require_fleet_access(&state, &headers)?;
    let mut virtual_machines = crate::virtual_machines::inventory()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    for machine in &mut virtual_machines {
        let settings = state
            .db
            .virtual_machine_settings(&machine.id)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        machine.enabled = settings.enabled;
        machine.all_workspaces = settings.all_workspaces;
        machine.workspace_ids = settings.workspace_ids;
        machine.can_run = settings.can_run;
        machine.registered = settings.registered;
        machine.used_for_discovery = settings.used_for.discovery;
        machine.used_for_validation = settings.used_for.validation;
        machine.allow_auto_scaling = settings.allow_auto_scaling;
    }
    let response = FleetVirtualMachinesResponse { virtual_machines };
    Ok((
        [
            (header::CONTENT_TYPE, PROTOBUF_CONTENT_TYPE),
            (header::CACHE_CONTROL, "no-store"),
        ],
        response.encode_to_vec(),
    ))
}

async fn set_virtual_machine_settings(
    State(state): State<HttpState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, StatusCode> {
    require_fleet_access(&state, &headers)?;
    protobuf_request(&headers)?;
    let request =
        FleetSetVirtualMachineSettingsRequest::decode(body).map_err(|_| StatusCode::BAD_REQUEST)?;
    if !valid_virtual_machine_settings_request(&request) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let inventory = crate::virtual_machines::inventory()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let credentials = CredentialStore::new().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    save_virtual_machine_settings(&state.db, &credentials, &inventory, request)
}

fn valid_virtual_machine_settings_request(request: &FleetSetVirtualMachineSettingsRequest) -> bool {
    let hyper_v = request
        .id
        .strip_prefix("hyper-v:")
        .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok());
    let tart = request.id.strip_prefix("tart:").is_some_and(|name| {
        !name.is_empty()
            && name.len() <= 120
            && !name.starts_with(['-', '.'])
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    });
    (hyper_v || tart)
        && request.workspace_ids.len() <= 128
        && (!request.all_workspaces || request.workspace_ids.is_empty())
        && request
            .workspace_ids
            .iter()
            .all(|id| uuid::Uuid::parse_str(id).is_ok())
        && request.workspace_ids.iter().collect::<HashSet<_>>().len() == request.workspace_ids.len()
        && (request.used_for_discovery || request.used_for_validation)
        && request.guest_username.len() <= 256
        && request.guest_password.len() <= 8192
        && (request.guest_username.is_empty() == request.guest_password.is_empty())
}

fn save_virtual_machine_settings(
    db: &HostDatabase,
    credentials: &CredentialStore,
    inventory: &[FleetVirtualMachine],
    request: FleetSetVirtualMachineSettingsRequest,
) -> Result<StatusCode, StatusCode> {
    if !inventory.iter().any(|machine| machine.id == request.id) {
        return Err(StatusCode::NOT_FOUND);
    }
    if request.allow_auto_scaling && request.id.starts_with("hyper-v:") {
        if !request.guest_username.is_empty() {
            credentials
                .save_vm_guest_credential(
                    &request.id,
                    &VmGuestCredential {
                        username: request.guest_username.clone(),
                        password: request.guest_password.clone(),
                    },
                )
                .map_err(|_| StatusCode::BAD_REQUEST)?;
        } else if credentials
            .load_vm_guest_credential(&request.id)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .is_none()
        {
            return Err(StatusCode::BAD_REQUEST);
        }
    }
    db.set_virtual_machine_settings(
        &request.id,
        &VirtualMachineSettings {
            registered: true,
            enabled: request.enabled,
            all_workspaces: request.all_workspaces,
            workspace_ids: request.workspace_ids,
            can_run: request.can_run,
            used_for: beale_contracts::swarm_container::ComputeUsage {
                discovery: request.used_for_discovery,
                validation: request.used_for_validation,
            },
            allow_auto_scaling: request.allow_auto_scaling,
        },
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn add_browser(
    State(state): State<HttpState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, StatusCode> {
    require_fleet_access(&state, &headers)?;
    protobuf_request(&headers)?;
    let request = FleetAddBrowserRequest::decode(body).map_err(|_| StatusCode::BAD_REQUEST)?;
    let path = crate::browsers::validate_manual(&request.name, &request.executable)
        .ok_or(StatusCode::BAD_REQUEST)?;
    let manual = state
        .db
        .manual_browsers()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if crate::browsers::detected_path(&path)
        || manual.len() >= 32
        || manual
            .iter()
            .any(|entry| std::path::Path::new(&entry.executable) == path)
    {
        return Err(StatusCode::CONFLICT);
    }
    let row = ManualBrowserRow {
        id: uuid::Uuid::new_v4().to_string(),
        name: request.name.trim().to_owned(),
        executable: path
            .into_os_string()
            .into_string()
            .map_err(|_| StatusCode::BAD_REQUEST)?,
    };
    state
        .db
        .add_manual_browser(&row)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::CREATED)
}

async fn remove_browser(
    State(state): State<HttpState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, StatusCode> {
    require_fleet_access(&state, &headers)?;
    protobuf_request(&headers)?;
    let request = FleetRemoveBrowserRequest::decode(body).map_err(|_| StatusCode::BAD_REQUEST)?;
    if uuid::Uuid::parse_str(&request.id).is_err() {
        return Err(StatusCode::BAD_REQUEST);
    }
    if state
        .db
        .remove_manual_browser(&request.id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(StatusCode::NOT_FOUND)
    }
}

async fn set_browser_settings(
    State(state): State<HttpState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, StatusCode> {
    require_fleet_access(&state, &headers)?;
    protobuf_request(&headers)?;
    let request =
        FleetSetBrowserSettingsRequest::decode(body).map_err(|_| StatusCode::BAD_REQUEST)?;
    if request.workspace_ids.len() > 128
        || (request.all_workspaces && !request.workspace_ids.is_empty())
        || request
            .workspace_ids
            .iter()
            .any(|id| uuid::Uuid::parse_str(id).is_err())
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let manual = state
        .db
        .manual_browsers()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !crate::browsers::inventory(&manual)
        .iter()
        .any(|browser| browser.id == request.id)
    {
        return Err(StatusCode::NOT_FOUND);
    }
    state
        .db
        .set_browser_settings(
            &request.id,
            &BrowserSettings {
                enabled: request.enabled,
                all_workspaces: request.all_workspaces,
                workspace_ids: request.workspace_ids,
            },
        )
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn set_preferred_browser(
    State(state): State<HttpState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, StatusCode> {
    require_fleet_access(&state, &headers)?;
    protobuf_request(&headers)?;
    let request =
        FleetSetPreferredBrowserRequest::decode(body).map_err(|_| StatusCode::BAD_REQUEST)?;
    let manual = state
        .db
        .manual_browsers()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let available = crate::browsers::inventory(&manual)
        .iter()
        .any(|browser| browser.id == request.id && browser.available);
    if !available {
        return Err(StatusCode::NOT_FOUND);
    }
    if !state
        .db
        .browser_settings(&request.id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .enabled
    {
        return Err(StatusCode::CONFLICT);
    }
    state
        .db
        .set_preferred_browser_id(&request.id)
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) fn authorized(headers: &HeaderMap, token: &str) -> bool {
    let Some(presented) = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
    else {
        return false;
    };
    presented.len() == token.len()
        && presented
            .as_bytes()
            .iter()
            .zip(token.as_bytes())
            .fold(0_u8, |difference, (left, right)| {
                difference | (left ^ right)
            })
            == 0
}

/// Master token (constant time) or an unrevoked paired-peer token. Used by
/// every Fleet control route a paired peer may reach; provisioning and pairing
/// administration stay master-token-only through [`authorized`].
pub(crate) fn fleet_authorized(headers: &HeaderMap, token: &str, db: &HostDatabase) -> bool {
    beale_storage::fleet_pairing::authorize_bearer(
        db,
        token,
        headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok()),
    )
}

async fn provision(
    State(state): State<HttpState>,
    headers: HeaderMap,
) -> Result<([(header::HeaderName, &'static str); 2], Vec<u8>), StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let mut candidate = [0_u8; 20];
    SystemRandom::new()
        .fill(&mut candidate)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let secret = state
        .db
        .get_or_create_fleet_totp_secret(&candidate)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let host = host_name().await;
    let encoded_host: String = url::form_urlencoded::byte_serialize(host.as_bytes()).collect();
    let uri = format!(
        "otpauth://totp/Beale:{encoded_host}?secret={}&issuer=Beale&algorithm=SHA1&digits=6&period=30",
        base32(&secret)
    );
    Ok((
        [
            (header::CONTENT_TYPE, PROTOBUF_CONTENT_TYPE),
            (header::CACHE_CONTROL, "no-store"),
        ],
        FleetTotpProvisioningResponse { otpauth_uri: uri }.encode_to_vec(),
    ))
}

async fn pair(
    State(state): State<HttpState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<([(header::HeaderName, &'static str); 2], Vec<u8>), StatusCode> {
    if headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        != Some(PROTOBUF_CONTENT_TYPE)
    {
        return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
    let request = FleetPairingRequest::decode(body).map_err(|_| StatusCode::BAD_REQUEST)?;
    let secret = state
        .db
        .fleet_totp_secret()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let now = Instant::now();
    let unix_seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .as_secs();
    let store =
        FleetPairingStore::open(state.db.clone()).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let token = {
        // Serializes redemption with administration; no await while held.
        let mut attempts = state
            .attempts
            .lock()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let mut guard = store
            .guard()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let outcome = attempts.redeem(&mut guard, &secret, &request.code, now, unix_seconds);
        store
            .save_guard(&guard)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        outcome?;
        let token = random_hex_token()?;
        store
            .issue(&token, PAIRED_CLIENT_LABEL, false, unix_ms())
            .map_err(|_| StatusCode::CONFLICT)?;
        token
    };
    Ok((
        [
            (header::CONTENT_TYPE, PROTOBUF_CONTENT_TYPE),
            (header::CACHE_CONTROL, "no-store"),
        ],
        FleetPairingResponse { token }.encode_to_vec(),
    ))
}

/// Local operator pairing control, authenticated by the master token only:
/// status, re-arm after lockout, secret rotation, token revocation, and
/// labeled token issue for host-to-host registration.
async fn pairing_admin(
    State(state): State<HttpState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<([(header::HeaderName, &'static str); 2], Vec<u8>), StatusCode> {
    if !authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    protobuf_request(&headers)?;
    let request = FleetPairingAdminRequest::decode(body).map_err(|_| StatusCode::BAD_REQUEST)?;
    let action =
        FleetPairingAdminAction::try_from(request.action).map_err(|_| StatusCode::BAD_REQUEST)?;
    let store =
        FleetPairingStore::open(state.db.clone()).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let internal = |_| StatusCode::INTERNAL_SERVER_ERROR;
    let issued_token = {
        let mut attempts = state
            .attempts
            .lock()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        match action {
            FleetPairingAdminAction::Status => String::new(),
            FleetPairingAdminAction::Rearm => {
                store.rearm().map_err(internal)?;
                attempts.retry_after = None;
                String::new()
            }
            FleetPairingAdminAction::RotateSecret => {
                let mut secret = [0_u8; 20];
                SystemRandom::new()
                    .fill(&mut secret)
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
                state
                    .db
                    .rotate_fleet_totp_secret(&secret)
                    .map_err(internal)?;
                store.reset_guard().map_err(internal)?;
                attempts.retry_after = None;
                String::new()
            }
            FleetPairingAdminAction::RevokeToken => {
                if uuid::Uuid::parse_str(&request.target).is_err() {
                    return Err(StatusCode::BAD_REQUEST);
                }
                if !store.revoke(&request.target).map_err(internal)? {
                    return Err(StatusCode::NOT_FOUND);
                }
                String::new()
            }
            FleetPairingAdminAction::RevokeAll => {
                store.revoke_all().map_err(internal)?;
                String::new()
            }
            FleetPairingAdminAction::IssueToken => {
                if !beale_contracts::swarms::valid_id(&request.target) {
                    return Err(StatusCode::BAD_REQUEST);
                }
                let token = random_hex_token()?;
                store
                    .issue(&token, &format!("peer:{}", request.target), true, unix_ms())
                    .map_err(|_| StatusCode::CONFLICT)?;
                token
            }
        }
    };
    let guard = store.guard().map_err(internal)?;
    let tokens = store
        .tokens()
        .map_err(internal)?
        .into_iter()
        .map(|token| FleetPairedToken {
            id: token.id,
            label: token.label,
            created_at_ms: token.created_ms,
        })
        .collect();
    Ok((
        [
            (header::CONTENT_TYPE, PROTOBUF_CONTENT_TYPE),
            (header::CACHE_CONTROL, "no-store"),
        ],
        FleetPairingStatus {
            locked: guard.locked,
            consecutive_failures: guard.failures,
            failure_limit: PAIRING_FAILURE_LIMIT,
            tokens,
            issued_token,
        }
        .encode_to_vec(),
    ))
}

async fn descriptor(
    State(state): State<HttpState>,
    headers: HeaderMap,
) -> Result<([(header::HeaderName, &'static str); 1], Vec<u8>), StatusCode> {
    require_fleet_access(&state, &headers)?;
    let (os_name, os_vendor) = match std::env::consts::OS {
        "windows" => ("Windows", "Microsoft"),
        "macos" => ("macOS", "Apple"),
        "linux" => ("Linux", "Linux"),
        _ => ("Other", "Other"),
    };
    let response = FleetAppServerDescriptor {
        service: SERVICE_NAME.to_owned(),
        host_name: host_name().await,
        os_name: os_name.to_owned(),
        os_vendor: os_vendor.to_owned(),
        cpu_architecture: match std::env::consts::ARCH {
            "x86_64" => beale_contracts::v1::FleetCpuArchitecture::Amd64 as i32,
            "aarch64" => beale_contracts::v1::FleetCpuArchitecture::Arm64 as i32,
            _ => beale_contracts::v1::FleetCpuArchitecture::Unknown as i32,
        },
        container_engine: match crate::docker::DockerStore::open_current(state.db.clone())
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .engine()
        {
            crate::docker::ContainerEngine::Docker => {
                beale_contracts::v1::FleetContainerEngine::Docker as i32
            }
            crate::docker::ContainerEngine::Podman => {
                beale_contracts::v1::FleetContainerEngine::Podman as i32
            }
        },
        protocol_major: PROTOCOL_MAJOR,
        protocol_minor: PROTOCOL_MINOR,
        allowed_research_tools: crate::research_tools::allowed_tools(&state.db)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        resources: tokio::task::spawn_blocking({
            let data_root = state.data_root.clone();
            move || crate::resources::snapshot(&data_root)
        })
        .await
        .ok(),
    };
    Ok((
        [(header::CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)],
        response.encode_to_vec(),
    ))
}
async fn host_name() -> String {
    let from_environment = std::env::var(if cfg!(windows) {
        "COMPUTERNAME"
    } else {
        "HOSTNAME"
    })
    .ok();
    if let Some(name) = from_environment.filter(|name| valid_name(name)) {
        return name;
    }
    let output = timeout(
        Duration::from_secs(2),
        Command::new("hostname").kill_on_drop(true).output(),
    )
    .await;
    if let Ok(Ok(output)) = output {
        let name = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if valid_name(&name) {
            return name;
        }
    }
    "App Server".to_owned()
}

fn valid_name(value: &str) -> bool {
    !value.trim().is_empty()
        && value.len() <= 100
        && value.chars().all(|character| !character.is_control())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    #[tokio::test]
    async fn research_tool_approvals_are_authenticated_and_catalog_bound() {
        let root =
            std::env::temp_dir().join(format!("beale-tools-example-{}", uuid::Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        crate::migrate(&db).unwrap();
        let app = router("example-token".to_owned(), db.clone(), root.clone());
        let request = |method: &str, path: &str, body: Vec<u8>, auth: bool| {
            let mut builder = Request::builder()
                .method(method)
                .uri(path)
                .header("content-type", PROTOBUF_CONTENT_TYPE);
            if auth {
                builder = builder.header("authorization", "Bearer example-token");
            }
            builder.body(Body::from(body)).unwrap()
        };
        assert_eq!(
            app.clone()
                .oneshot(request("GET", FLEET_RESEARCH_TOOLS_PATH, vec![], false))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            app.clone()
                .oneshot(request("GET", FLEET_RESEARCH_TOOLS_PATH, vec![], true))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        let unknown = FleetSetResearchToolSettingsRequest {
            id: "unknown".to_owned(),
            preference: 2,
        };
        assert_eq!(
            app.clone()
                .oneshot(request(
                    "POST",
                    FLEET_RESEARCH_TOOL_SETTINGS_PATH,
                    unknown.encode_to_vec(),
                    true
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );
        let setting = FleetSetResearchToolSettingsRequest {
            id: "subfinder".to_owned(),
            preference: 2,
        };
        assert!(
            crate::allowed_tools(&db)
                .unwrap()
                .iter()
                .all(|t| t.preference == 0)
        );
        assert_eq!(
            app.clone()
                .oneshot(request(
                    "POST",
                    FLEET_RESEARCH_TOOL_SETTINGS_PATH,
                    setting.encode_to_vec(),
                    false
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            app.clone()
                .oneshot(request(
                    "POST",
                    FLEET_RESEARCH_TOOL_SETTINGS_PATH,
                    setting.encode_to_vec(),
                    true
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            app.clone()
                .oneshot(request(
                    "POST",
                    "/v1/fleet/research-tools/install",
                    vec![],
                    true
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
        let response = app
            .oneshot(request("GET", FLEET_RESEARCH_TOOLS_PATH, vec![], true))
            .await
            .unwrap();
        let bytes = axum::body::to_bytes(response.into_body(), 16_384)
            .await
            .unwrap();
        let catalog = FleetResearchToolsResponse::decode(bytes).unwrap();
        assert!(
            catalog
                .tools
                .iter()
                .any(|tool| tool.id == "subfinder" && tool.preference == 2)
        );
        for id in ["nmap", "httpx", "katana", "ffuf", "nuclei", "zap", "ghidra"] {
            let tool = catalog.tools.iter().find(|tool| tool.id == id).unwrap();
            assert!(tool.preference == 0, "{id}");
        }
        for id in [
            "jq",
            "unfurl",
            "syft",
            "shellcheck",
            "actionlint",
            "lighthouse",
            "html-validate",
            "spectral",
        ] {
            assert!(!catalog.tools.iter().any(|tool| tool.id == id), "{id}");
        }
        let allowed = crate::allowed_tools(&db).unwrap();
        assert_eq!(
            allowed.len(),
            beale_contracts::research_tools::CATALOG.len()
        );
        assert_eq!(
            allowed
                .iter()
                .find(|t| t.id == "subfinder")
                .unwrap()
                .preference,
            2
        );
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn virtual_machine_settings_require_a_detected_id_and_persist_run_allowance() {
        let root = std::env::temp_dir().join(format!("beale-vm-example-{}", uuid::Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        crate::migrate(&db).unwrap();
        let id = "hyper-v:00000000-0000-4000-8000-000000000001".to_owned();
        let inventory = vec![FleetVirtualMachine {
            id: id.clone(),
            name: "Example VM".to_owned(),
            provider: "Hyper-V".to_owned(),
            state: "Off".to_owned(),
            generation: 2,
            enabled: true,
            all_workspaces: true,
            workspace_ids: Vec::new(),
            can_run: false,
            registered: false,
            used_for_discovery: true,
            used_for_validation: true,
            allow_auto_scaling: false,
        }];
        assert_eq!(
            db.virtual_machine_settings(&id).unwrap(),
            VirtualMachineSettings::default()
        );
        let request = FleetSetVirtualMachineSettingsRequest {
            id: id.clone(),
            enabled: true,
            all_workspaces: false,
            workspace_ids: vec![uuid::Uuid::nil().to_string()],
            can_run: true,
            used_for_discovery: true,
            used_for_validation: false,
            allow_auto_scaling: true,
            guest_username: "ExampleUser".into(),
            guest_password: "example-password".into(),
        };
        let credentials = CredentialStore::at(root.clone());
        assert!(valid_virtual_machine_settings_request(&request));
        assert_eq!(
            save_virtual_machine_settings(&db, &credentials, &[], request.clone()),
            Err(StatusCode::NOT_FOUND)
        );
        assert_eq!(
            save_virtual_machine_settings(&db, &credentials, &inventory, request.clone()),
            Ok(StatusCode::NO_CONTENT)
        );
        assert_eq!(
            credentials
                .load_vm_guest_credential(&id)
                .unwrap()
                .unwrap()
                .username,
            "ExampleUser"
        );
        let mut invalid = request.clone();
        invalid.workspace_ids.push(uuid::Uuid::nil().to_string());
        assert!(!valid_virtual_machine_settings_request(&invalid));
        let mut invalid_usage = request.clone();
        invalid_usage.used_for_discovery = false;
        assert!(!valid_virtual_machine_settings_request(&invalid_usage));
        drop(db);
        let reopened = HostDatabase::open(&root).unwrap();
        crate::migrate(&reopened).unwrap();
        let saved = reopened.virtual_machine_settings(&id).unwrap();
        assert!(saved.registered);
        assert!(saved.enabled && saved.can_run);
        assert!(!saved.all_workspaces);
        assert_eq!(saved.workspace_ids, request.workspace_ids);
        assert!(saved.used_for.discovery);
        assert!(!saved.used_for.validation);
        drop(reopened);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn browser_inventory_requires_auth_and_persists_manual_entries() {
        let root =
            std::env::temp_dir().join(format!("beale-browser-example-{}", uuid::Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        crate::migrate(&db).unwrap();
        let app = router("example-token".to_owned(), db.clone(), root.clone());
        let request = |method: &str, path: &str, body: Vec<u8>, authenticated: bool| {
            let mut builder = Request::builder()
                .method(method)
                .uri(path)
                .header("content-type", PROTOBUF_CONTENT_TYPE);
            if authenticated {
                builder = builder.header("authorization", "Bearer example-token");
            }
            builder.body(Body::from(body)).unwrap()
        };
        assert_eq!(
            app.clone()
                .oneshot(request("GET", FLEET_BROWSERS_PATH, vec![], false))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            app.clone()
                .oneshot(request("GET", FLEET_BROWSERS_PATH, vec![], true))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            app.clone()
                .oneshot(request("GET", FLEET_VIRTUAL_MACHINES_PATH, vec![], false))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            app.clone()
                .oneshot(request("GET", FLEET_VIRTUAL_MACHINES_PATH, vec![], true))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            app.clone()
                .oneshot(request(
                    "POST",
                    FLEET_VIRTUAL_MACHINE_SETTINGS_PATH,
                    vec![],
                    false,
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            app.clone()
                .oneshot(request(
                    "POST",
                    FLEET_VIRTUAL_MACHINE_SETTINGS_PATH,
                    vec![],
                    true,
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            app.clone()
                .oneshot(request(
                    "POST",
                    FLEET_BROWSERS_PATH,
                    FleetAddBrowserRequest {
                        name: "Example Browser".to_owned(),
                        executable: "relative/browser".to_owned()
                    }
                    .encode_to_vec(),
                    true
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );

        let executable = root.join(if cfg!(windows) {
            "example-browser.exe"
        } else {
            "example-browser"
        });
        std::fs::write(&executable, b"example").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let add = FleetAddBrowserRequest {
            name: "Example Browser".to_owned(),
            executable: executable.to_string_lossy().into_owned(),
        };
        assert_eq!(
            app.clone()
                .oneshot(request(
                    "POST",
                    FLEET_BROWSERS_PATH,
                    add.encode_to_vec(),
                    true
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::CREATED
        );
        let listed = app
            .clone()
            .oneshot(request("GET", FLEET_BROWSERS_PATH, vec![], true))
            .await
            .unwrap();
        let bytes = axum::body::to_bytes(listed.into_body(), 4096)
            .await
            .unwrap();
        let inventory = FleetBrowsersResponse::decode(bytes).unwrap();
        let manual = inventory
            .browsers
            .iter()
            .find(|browser| browser.name == "Example Browser")
            .unwrap();
        assert!(manual.manual && manual.available && manual.enabled && manual.all_workspaces);
        let id = manual.id.clone();
        assert!(!format!("{inventory:?}").contains(&executable.to_string_lossy().to_string()));

        let preference = FleetSetPreferredBrowserRequest { id: id.clone() };
        assert_eq!(
            app.clone()
                .oneshot(request(
                    "POST",
                    FLEET_BROWSER_PREFERRED_PATH,
                    preference.encode_to_vec(),
                    false
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            app.clone()
                .oneshot(request(
                    "POST",
                    FLEET_BROWSER_PREFERRED_PATH,
                    preference.encode_to_vec(),
                    true
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::NO_CONTENT
        );
        let listed = app
            .clone()
            .oneshot(request("GET", FLEET_BROWSERS_PATH, vec![], true))
            .await
            .unwrap();
        let bytes = axum::body::to_bytes(listed.into_body(), 4096)
            .await
            .unwrap();
        let inventory = FleetBrowsersResponse::decode(bytes).unwrap();
        assert!(
            inventory
                .browsers
                .iter()
                .find(|browser| browser.id == id)
                .unwrap()
                .preferred
        );

        let workspace_id = uuid::Uuid::nil().to_string();
        let settings = FleetSetBrowserSettingsRequest {
            id: id.clone(),
            enabled: false,
            all_workspaces: false,
            workspace_ids: vec![workspace_id.clone()],
        };
        assert_eq!(
            app.clone()
                .oneshot(request(
                    "POST",
                    FLEET_BROWSER_SETTINGS_PATH,
                    settings.encode_to_vec(),
                    false
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            app.clone()
                .oneshot(request(
                    "POST",
                    FLEET_BROWSER_SETTINGS_PATH,
                    settings.encode_to_vec(),
                    true
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::NO_CONTENT
        );

        drop(app);
        drop(db);
        let reopened = HostDatabase::open(&root).unwrap();
        crate::migrate(&reopened).unwrap();
        assert_eq!(reopened.manual_browsers().unwrap().len(), 1);
        assert_eq!(
            reopened.preferred_browser_id().unwrap().as_deref(),
            Some(id.as_str())
        );
        assert_eq!(
            reopened.browser_settings(&id).unwrap(),
            BrowserSettings {
                enabled: false,
                all_workspaces: false,
                workspace_ids: vec![workspace_id],
            }
        );
        let app = router("example-token".to_owned(), reopened, root.clone());
        let listed = app
            .clone()
            .oneshot(request("GET", FLEET_BROWSERS_PATH, vec![], true))
            .await
            .unwrap();
        let bytes = axum::body::to_bytes(listed.into_body(), 4096)
            .await
            .unwrap();
        let inventory = FleetBrowsersResponse::decode(bytes).unwrap();
        let manual = inventory
            .browsers
            .iter()
            .find(|browser| browser.id == id)
            .unwrap();
        assert!(!manual.enabled && !manual.all_workspaces && manual.workspace_ids.len() == 1);
        assert!(!manual.preferred);
        let remove = FleetRemoveBrowserRequest { id: id.clone() }.encode_to_vec();
        assert_eq!(
            app.oneshot(request("POST", FLEET_BROWSER_REMOVE_PATH, remove, true))
                .await
                .unwrap()
                .status(),
            StatusCode::NO_CONTENT
        );
        let reopened = HostDatabase::open(&root).unwrap();
        crate::migrate(&reopened).unwrap();
        assert_eq!(
            reopened.browser_settings(&id).unwrap().workspace_ids.len(),
            0
        );
        assert!(reopened.preferred_browser_id().unwrap().is_none());
        drop(reopened);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn totp_matches_rfc_vector_and_limits_replay_and_guesses() {
        let secret = b"12345678901234567890";
        assert_eq!(base32(secret), "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        assert_eq!(totp(secret, 59 / 30).as_deref(), Some("287082"));
        let now = Instant::now();
        let mut attempts = Attempts::default();
        let mut guard = PairingGuard::default();
        assert_eq!(
            attempts.redeem(&mut guard, secret, "000000", now, 59),
            Err(StatusCode::UNAUTHORIZED)
        );
        assert_eq!(
            attempts.redeem(&mut guard, secret, "287082", now, 59),
            Err(StatusCode::TOO_MANY_REQUESTS)
        );
        assert!(
            attempts
                .redeem(
                    &mut guard,
                    secret,
                    "287082",
                    now + Duration::from_secs(1),
                    59
                )
                .is_ok()
        );
        assert_eq!(guard.failures, 0);
        assert_eq!(
            attempts.redeem(
                &mut guard,
                secret,
                "287082",
                now + Duration::from_secs(2),
                59
            ),
            Err(StatusCode::UNAUTHORIZED)
        );
        assert_eq!(
            attempts.redeem(
                &mut guard,
                secret,
                "000000",
                now + Duration::from_secs(2),
                89
            ),
            Err(StatusCode::TOO_MANY_REQUESTS)
        );
        assert_eq!(
            attempts.redeem(
                &mut guard,
                secret,
                "000000",
                now + Duration::from_secs(3),
                89
            ),
            Err(StatusCode::UNAUTHORIZED)
        );
        assert_eq!(
            attempts.redeem(
                &mut guard,
                secret,
                "000000",
                now + Duration::from_secs(4),
                89
            ),
            Err(StatusCode::TOO_MANY_REQUESTS)
        );
    }

    #[test]
    fn each_window_step_redeems_once_without_rejecting_earlier_unused_steps() {
        let secret = b"12345678901234567890";
        let unix = 100 * 30;
        let [previous, current, next] = [99, 100, 101].map(|step| totp(secret, step).unwrap());
        assert!(previous != current && current != next && previous != next);
        let mut attempts = Attempts::default();
        let mut guard = PairingGuard::default();
        let mut at = Instant::now();
        let mut redeem = |code: &str, unix: u64| {
            at += Duration::from_secs(120);
            attempts.redeem(&mut guard, secret, code, at, unix)
        };
        // A later step is accepted first; the earlier valid step still works.
        assert!(redeem(&next, unix).is_ok());
        assert!(redeem(&current, unix).is_ok());
        assert_eq!(redeem(&current, unix), Err(StatusCode::UNAUTHORIZED));
        assert_eq!(redeem(&next, unix), Err(StatusCode::UNAUTHORIZED));
        assert!(redeem(&previous, unix).is_ok());
        assert_eq!(redeem(&previous, unix), Err(StatusCode::UNAUTHORIZED));
        // Steps outside the window are pruned and never accepted.
        let later = 103 * 30;
        assert_eq!(redeem(&next, later), Err(StatusCode::UNAUTHORIZED));
        assert!(redeem(&totp(secret, 103).unwrap(), later).is_ok());
        assert_eq!(guard.used_steps, vec![103]);
    }

    #[test]
    fn consecutive_failures_lock_pairing_until_rearmed() {
        let secret = b"12345678901234567890";
        let unix = 200 * 30;
        let valid = totp(secret, 200).unwrap();
        let wrong = if valid == "000000" {
            "000001"
        } else {
            "000000"
        };
        let mut attempts = Attempts::default();
        let mut guard = PairingGuard::default();
        let mut at = Instant::now();
        for attempt in 1..PAIRING_FAILURE_LIMIT {
            at += Duration::from_secs(120);
            assert_eq!(
                attempts.redeem(&mut guard, secret, wrong, at, unix),
                Err(StatusCode::UNAUTHORIZED),
                "{attempt}"
            );
        }
        at += Duration::from_secs(120);
        assert_eq!(
            attempts.redeem(&mut guard, secret, wrong, at, unix),
            Err(StatusCode::LOCKED)
        );
        assert!(guard.locked);
        // A locked host rejects even the valid code without counting it.
        at += Duration::from_secs(3_600);
        assert_eq!(
            attempts.redeem(&mut guard, secret, &valid, at, unix),
            Err(StatusCode::LOCKED)
        );
        assert_eq!(guard.failures, PAIRING_FAILURE_LIMIT);
        assert!(guard.used_steps.is_empty());
        guard.locked = false;
        guard.failures = 0;
        assert!(
            attempts
                .redeem(&mut guard, secret, &valid, at, unix)
                .is_ok()
        );
    }

    #[tokio::test]
    async fn descriptor_requires_auth_and_is_always_available() {
        let root =
            std::env::temp_dir().join(format!("beale-fleet-example-{}", uuid::Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        crate::migrate(&db).unwrap();
        let app = router("example-token".to_owned(), db.clone(), root.clone());
        let request = || {
            Request::builder()
                .uri(FLEET_DESCRIPTOR_PATH)
                .header("authorization", "Bearer example-token")
                .body(Body::empty())
                .unwrap()
        };
        let missing_token = Request::builder()
            .uri(FLEET_DESCRIPTOR_PATH)
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(missing_token).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            app.clone().oneshot(request()).await.unwrap().status(),
            StatusCode::OK
        );
        let provision_request = |with_token| {
            let mut builder = Request::builder().uri(FLEET_TOTP_PROVISION_PATH);
            if with_token {
                builder = builder.header("authorization", "Bearer example-token");
            }
            builder.body(Body::empty()).unwrap()
        };
        assert_eq!(
            app.clone()
                .oneshot(provision_request(false))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            app.clone()
                .oneshot(provision_request(true))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        assert!(db.fleet_totp_secret().unwrap().is_some());
        db.set_research_tool_settings("ripgrep", 1).unwrap();
        db.set_research_tool_settings("ghidra", 2).unwrap();
        let response = app.clone().oneshot(request()).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let descriptor = FleetAppServerDescriptor::decode(
            axum::body::to_bytes(response.into_body(), 4_096)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(descriptor.service, SERVICE_NAME);
        assert!(!descriptor.host_name.is_empty());
        assert!(!descriptor.os_name.is_empty());
        assert!(!descriptor.os_vendor.is_empty());
        assert_eq!(
            descriptor.cpu_architecture,
            match std::env::consts::ARCH {
                "x86_64" => beale_contracts::v1::FleetCpuArchitecture::Amd64 as i32,
                "aarch64" => beale_contracts::v1::FleetCpuArchitecture::Arm64 as i32,
                _ => beale_contracts::v1::FleetCpuArchitecture::Unknown as i32,
            }
        );
        assert_eq!(descriptor.protocol_minor, PROTOCOL_MINOR);
        assert_eq!(
            descriptor.container_engine,
            beale_contracts::v1::FleetContainerEngine::Docker as i32
        );
        assert_eq!(
            descriptor.allowed_research_tools.len(),
            beale_contracts::research_tools::CATALOG.len()
        );
        assert_eq!(
            descriptor
                .allowed_research_tools
                .iter()
                .find(|t| t.id == "ripgrep")
                .unwrap()
                .preference,
            1
        );
        assert_eq!(
            descriptor
                .allowed_research_tools
                .iter()
                .find(|t| t.id == "ghidra")
                .unwrap()
                .preference,
            2
        );
        let resources = descriptor.resources.expect("host resources");
        assert!(resources.cpu_logical_cores > 0);
        assert!(resources.memory_total_bytes > 0);
        assert!(resources.memory_total_bytes >= resources.memory_available_bytes);
        assert!(resources.disk_total_bytes > 0);
        assert!(resources.disk_total_bytes >= resources.disk_available_bytes);
        let provisioning = app.clone().oneshot(provision_request(true)).await.unwrap();
        assert_eq!(provisioning.status(), StatusCode::OK);
        let reply = FleetTotpProvisioningResponse::decode(
            axum::body::to_bytes(provisioning.into_body(), 4096)
                .await
                .unwrap(),
        )
        .unwrap();
        assert!(reply.otpauth_uri.starts_with("otpauth://totp/Beale:"));
        assert!(
            reply
                .otpauth_uri
                .contains("algorithm=SHA1&digits=6&period=30")
        );
        let secret = db.fleet_totp_secret().unwrap().unwrap();
        let counter = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
            / 30;
        let code = totp(&secret, counter).unwrap();
        let pair_request = || {
            Request::builder()
                .method("POST")
                .uri(FLEET_PAIR_PATH)
                .header("content-type", PROTOBUF_CONTENT_TYPE)
                .body(Body::from(
                    FleetPairingRequest { code: code.clone() }.encode_to_vec(),
                ))
                .unwrap()
        };
        let paired = app.clone().oneshot(pair_request()).await.unwrap();
        assert_eq!(paired.status(), StatusCode::OK);
        let token = FleetPairingResponse::decode(
            axum::body::to_bytes(paired.into_body(), 4096)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_ne!(token.token, "example-token");
        assert!(token.token.len() == 64 && token.token.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(
            app.oneshot(pair_request()).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    fn bearer_request(method: &str, path: &str, bearer: &str, body: Vec<u8>) -> Request<Body> {
        Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", PROTOBUF_CONTENT_TYPE)
            .header("authorization", format!("Bearer {bearer}"))
            .body(Body::from(body))
            .unwrap()
    }

    async fn admin(
        app: &Router,
        bearer: &str,
        action: FleetPairingAdminAction,
        target: &str,
    ) -> (StatusCode, Option<FleetPairingStatus>) {
        let request = FleetPairingAdminRequest {
            action: action as i32,
            target: target.to_owned(),
        };
        let response = app
            .clone()
            .oneshot(bearer_request(
                "POST",
                FLEET_PAIRING_ADMIN_PATH,
                bearer,
                request.encode_to_vec(),
            ))
            .await
            .unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 65_536)
            .await
            .unwrap();
        (
            status,
            FleetPairingStatus::decode(bytes)
                .ok()
                .filter(|_| status == StatusCode::OK),
        )
    }

    async fn pair_with(app: &Router, code: String) -> (StatusCode, String) {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(FLEET_PAIR_PATH)
                    .header("content-type", PROTOBUF_CONTENT_TYPE)
                    .body(Body::from(FleetPairingRequest { code }.encode_to_vec()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 4_096)
            .await
            .unwrap();
        let token = FleetPairingResponse::decode(bytes)
            .map(|reply| reply.token)
            .unwrap_or_default();
        (status, token)
    }

    fn current_code(db: &HostDatabase) -> String {
        let step = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
            / 30;
        totp(&db.fleet_totp_secret().unwrap().unwrap(), step).unwrap()
    }

    #[tokio::test]
    async fn paired_peer_tokens_reach_fleet_routes_and_are_revocable() {
        use beale_contracts::{
            swarm_container::CONFIGURATIONS_PATH, swarm_host::HOST_EXECUTION_PATH,
        };
        let root =
            std::env::temp_dir().join(format!("beale-pairing-example-{}", uuid::Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        crate::migrate(&db).unwrap();
        let app = router("example-token".to_owned(), db.clone(), root.clone());
        let status = |request: Request<Body>| {
            let app = app.clone();
            async move { app.oneshot(request).await.unwrap().status() }
        };
        assert_eq!(
            status(bearer_request(
                "GET",
                FLEET_TOTP_PROVISION_PATH,
                "example-token",
                vec![]
            ))
            .await,
            StatusCode::OK
        );
        let (paired, peer) = pair_with(&app, current_code(&db)).await;
        assert_eq!(paired, StatusCode::OK);
        // The peer token authenticates every Fleet control route the master
        // token served for paired hosts.
        for path in [
            FLEET_DESCRIPTOR_PATH,
            FLEET_BROWSERS_PATH,
            FLEET_RESEARCH_TOOLS_PATH,
            HOST_EXECUTION_PATH,
            CONFIGURATIONS_PATH,
        ] {
            assert_eq!(
                status(bearer_request("GET", path, &peer, vec![])).await,
                StatusCode::OK,
                "{path}"
            );
        }
        // Provisioning and pairing administration stay master-token-only.
        assert_eq!(
            status(bearer_request(
                "GET",
                FLEET_TOTP_PROVISION_PATH,
                &peer,
                vec![]
            ))
            .await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            admin(&app, &peer, FleetPairingAdminAction::Status, "")
                .await
                .0,
            StatusCode::UNAUTHORIZED
        );
        let (code, Some(listed)) =
            admin(&app, "example-token", FleetPairingAdminAction::Status, "").await
        else {
            panic!("pairing status unavailable");
        };
        assert_eq!(code, StatusCode::OK);
        assert!(!listed.locked && listed.failure_limit == PAIRING_FAILURE_LIMIT);
        assert_eq!(listed.tokens.len(), 1);
        assert!(!format!("{listed:?}").contains(&peer));
        let paired_id = listed.tokens[0].id.clone();

        // Host-to-host registration receives a labeled token that replaces
        // the previous one for the same peer host.
        let (_, first) = admin(
            &app,
            "example-token",
            FleetPairingAdminAction::IssueToken,
            "host-example",
        )
        .await;
        let first = first.unwrap().issued_token;
        let (_, second) = admin(
            &app,
            "example-token",
            FleetPairingAdminAction::IssueToken,
            "host-example",
        )
        .await;
        let second = second.unwrap();
        assert_eq!(second.tokens.len(), 2);
        assert_eq!(
            status(bearer_request("GET", FLEET_DESCRIPTOR_PATH, &first, vec![])).await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            status(bearer_request(
                "GET",
                FLEET_DESCRIPTOR_PATH,
                &second.issued_token,
                vec![]
            ))
            .await,
            StatusCode::OK
        );
        assert_eq!(
            admin(
                &app,
                "example-token",
                FleetPairingAdminAction::IssueToken,
                "bad host"
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );

        // Rotation replaces the authenticator secret and re-arms pairing.
        let before = db.fleet_totp_secret().unwrap().unwrap();
        let stale_code = current_code(&db);
        assert_eq!(
            admin(
                &app,
                "example-token",
                FleetPairingAdminAction::RotateSecret,
                ""
            )
            .await
            .0,
            StatusCode::OK
        );
        assert_ne!(db.fleet_totp_secret().unwrap().unwrap(), before);
        let fresh_code = current_code(&db);
        if stale_code != fresh_code {
            assert_eq!(
                pair_with(&app, stale_code).await.0,
                StatusCode::UNAUTHORIZED
            );
            admin(&app, "example-token", FleetPairingAdminAction::Rearm, "").await;
        }

        // A persisted lockout rejects valid codes until the operator re-arms.
        FleetPairingStore::open(db.clone())
            .unwrap()
            .save_guard(&PairingGuard {
                failures: PAIRING_FAILURE_LIMIT,
                locked: true,
                used_steps: Vec::new(),
            })
            .unwrap();
        assert_eq!(
            pair_with(&app, fresh_code.clone()).await.0,
            StatusCode::LOCKED
        );
        let (_, Some(locked)) =
            admin(&app, "example-token", FleetPairingAdminAction::Status, "").await
        else {
            panic!("pairing status unavailable");
        };
        assert!(locked.locked);
        let (_, Some(rearmed)) =
            admin(&app, "example-token", FleetPairingAdminAction::Rearm, "").await
        else {
            panic!("pairing status unavailable");
        };
        assert!(!rearmed.locked && rearmed.consecutive_failures == 0);
        let (repaired, third) = pair_with(&app, fresh_code).await;
        assert_eq!(repaired, StatusCode::OK);

        // Revocation by id and revoke-all; the master token keeps working.
        assert_eq!(
            admin(
                &app,
                "example-token",
                FleetPairingAdminAction::RevokeToken,
                &paired_id
            )
            .await
            .0,
            StatusCode::OK
        );
        assert_eq!(
            admin(
                &app,
                "example-token",
                FleetPairingAdminAction::RevokeToken,
                &paired_id
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            status(bearer_request("GET", FLEET_DESCRIPTOR_PATH, &peer, vec![])).await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            status(bearer_request("GET", FLEET_DESCRIPTOR_PATH, &third, vec![])).await,
            StatusCode::OK
        );
        let (_, Some(cleared)) = admin(
            &app,
            "example-token",
            FleetPairingAdminAction::RevokeAll,
            "",
        )
        .await
        else {
            panic!("pairing status unavailable");
        };
        assert!(cleared.tokens.is_empty());
        for token in [&third, &second.issued_token] {
            assert_eq!(
                status(bearer_request("GET", FLEET_DESCRIPTOR_PATH, token, vec![])).await,
                StatusCode::UNAUTHORIZED
            );
        }
        assert_eq!(
            status(bearer_request(
                "GET",
                FLEET_DESCRIPTOR_PATH,
                "example-token",
                vec![]
            ))
            .await,
            StatusCode::OK
        );
        drop(app);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
