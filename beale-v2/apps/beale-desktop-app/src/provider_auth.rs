use beale_contracts::{
    AUTH_API_KEY_PATH, AUTH_PROVE_PATH, AUTH_STATUS_PATH, AUTH_SUBSCRIPTION_FORGET_PATH,
    AUTH_SUBSCRIPTION_START_PATH, CONTROL_CHALLENGE_BYTES, DAYBREAK_MODE_PATH, LEAD_PROVIDER_PATH,
    PROTOBUF_CONTENT_TYPE, SOURCE_PRIORITY_PATH, control_proof,
    v1::{
        AuthMethod, ControlChallengeRequest, ControlChallengeResponse, DaybreakMode,
        ProviderAuthStatusResponse, ProviderId, ProviderRequest, SetApiKeyRequest,
        SetDaybreakModeRequest, SetSourcePriorityRequest, StartSubscriptionResponse,
    },
    workspace_mode::WorkspaceMode,
};
use prost::Message;
use reqwest::{Client, StatusCode, header::CONTENT_TYPE};
use std::{net::SocketAddr, path::PathBuf};

pub(crate) fn launch_official_sign_in(provider: ProviderId) -> Result<&'static str, String> {
    #[cfg(windows)]
    {
        use std::process::Command;
        match provider {
            ProviderId::Openai => {
                // Codex Desktop can bundle the CLI outside Beale's inherited PATH.
                let script = "$cli = (Get-Command codex -ErrorAction SilentlyContinue | Select-Object -First 1).Source; if (-not $cli) { $root = Join-Path $env:LOCALAPPDATA 'OpenAI\\Codex\\bin'; $cli = Get-ChildItem -LiteralPath $root -Filter codex.exe -Recurse -ErrorAction SilentlyContinue | Sort-Object LastWriteTimeUtc -Descending | Select-Object -First 1 -ExpandProperty FullName }; if (-not $cli) { $package = Get-AppxPackage -Name OpenAI.Codex -ErrorAction SilentlyContinue | Sort-Object Version -Descending | Select-Object -First 1; if ($package) { $candidate = Join-Path $package.InstallLocation 'app\\resources\\codex.exe'; if (Test-Path -LiteralPath $candidate) { $cli = $candidate } } }; if (-not $cli) { exit 2 }; Start-Process -FilePath $cli -ArgumentList login -WindowStyle Normal";
                let status = Command::new("powershell.exe")
                    .args(["-NoProfile", "-NonInteractive", "-Command", script])
                    .status()
                    .map_err(|_| "Could not open the Codex sign-in terminal".to_owned())?;
                if !status.success() {
                    return Err("Could not find Codex CLI on PATH or in Codex Desktop.".to_owned());
                }
                Ok("Complete sign-in in the Codex terminal. Beale will detect it automatically.")
            }
            ProviderId::Anthropic => {
                let installed = Command::new("where.exe")
                    .arg("claude")
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()
                    .is_ok_and(|status| status.success());
                if !installed {
                    return Err("Install the official Claude CLI before signing in.".to_owned());
                }
                let status = Command::new("powershell.exe")
                    .args(["-NoProfile", "-NonInteractive", "-Command", "Start-Process -FilePath cmd.exe -ArgumentList '/k claude auth login --claudeai' -WindowStyle Normal"])
                    .status().map_err(|_| "Could not open the Claude sign-in terminal".to_owned())?;
                if !status.success() {
                    return Err("Could not open the Claude sign-in terminal".to_owned());
                }
                Ok("Complete sign-in in the Claude terminal. Beale will detect it automatically.")
            }
            ProviderId::Zai => {
                let base = std::env::var_os("LOCALAPPDATA")
                    .ok_or("ZCode is not installed on this host")?;
                let path = PathBuf::from(base)
                    .join("Programs")
                    .join("ZCode")
                    .join("ZCode.exe");
                Command::new(path).spawn().map_err(|_| {
                    "Could not open ZCode. Install it and sign in there.".to_owned()
                })?;
                Ok("In ZCode Model Settings, connect Z.ai. Beale will detect it automatically.")
            }
            _ => Err("Unsupported external subscription provider".to_owned()),
        }
    }
    #[cfg(target_os = "macos")]
    {
        use std::process::Command;
        match provider {
            ProviderId::Openai => {
                let status = Command::new("osascript")
                    .args([
                        "-e",
                        "tell application \"Terminal\" to do script \"codex login\"",
                        "-e",
                        "tell application \"Terminal\" to activate",
                    ])
                    .status()
                    .map_err(|_| "Could not open the Codex sign-in terminal".to_owned())?;
                if !status.success() {
                    return Err("Could not open the Codex sign-in terminal".to_owned());
                }
                Ok("Complete sign-in in the Codex terminal. Beale will detect it automatically.")
            }
            ProviderId::Anthropic => {
                let status = Command::new("osascript").args(["-e", "tell application \"Terminal\" to do script \"claude auth login --claudeai\"", "-e", "tell application \"Terminal\" to activate"])
                    .status().map_err(|_| "Could not open the Claude sign-in terminal".to_owned())?;
                if !status.success() {
                    return Err("Could not open the Claude sign-in terminal".to_owned());
                }
                Ok("Complete sign-in in the Claude terminal. Beale will detect it automatically.")
            }
            ProviderId::Zai => {
                let status = Command::new("open")
                    .args(["-a", "ZCode"])
                    .status()
                    .map_err(|_| "Could not open ZCode".to_owned())?;
                if !status.success() {
                    return Err("Could not open ZCode".to_owned());
                }
                Ok("In ZCode Model Settings, connect Z.ai. Beale will detect it automatically.")
            }
            _ => Err("Unsupported external subscription provider".to_owned()),
        }
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        use std::process::Command;
        match provider {
            ProviderId::Openai => {
                Command::new("x-terminal-emulator")
                    .args(["-e", "codex", "login"])
                    .spawn()
                    .map_err(|_| "Open a terminal and run: codex login".to_owned())?;
                Ok("Complete sign-in in the Codex terminal. Beale will detect it automatically.")
            }
            ProviderId::Anthropic => {
                Command::new("x-terminal-emulator")
                    .args(["-e", "claude", "auth", "login", "--claudeai"])
                    .spawn()
                    .map_err(|_| {
                        "Open a terminal and run: claude auth login --claudeai".to_owned()
                    })?;
                Ok("Complete sign-in in the Claude terminal. Beale will detect it automatically.")
            }
            ProviderId::Zai => {
                Command::new("zcode")
                    .spawn()
                    .map_err(|_| "Open ZCode and connect Z.ai in Model Settings".to_owned())?;
                Ok("In ZCode Model Settings, connect Z.ai. Beale will detect it automatically.")
            }
            _ => Err("Unsupported external subscription provider".to_owned()),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AuthStatus {
    pub subscription: bool,
    pub api_key: bool,
    pub in_progress: bool,
    pub error: String,
    pub source_priority: AuthMethod,
}

impl Default for AuthStatus {
    fn default() -> Self {
        Self {
            subscription: false,
            api_key: false,
            in_progress: false,
            error: String::new(),
            source_priority: AuthMethod::Subscription,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AuthSnapshot {
    pub providers: [AuthStatus; 5],
    pub lead: Option<ProviderId>,
    pub lead_custom_provider_id: String,
    pub daybreak_mode: DaybreakMode,
    pub daybreak_modes: [DaybreakMode; 6],
}

impl Default for AuthSnapshot {
    fn default() -> Self {
        Self {
            providers: Default::default(),
            lead: None,
            lead_custom_provider_id: String::new(),
            daybreak_mode: DaybreakMode::Blue,
            daybreak_modes: [
                DaybreakMode::Blue,
                DaybreakMode::None,
                DaybreakMode::None,
                DaybreakMode::None,
                DaybreakMode::None,
                DaybreakMode::None,
            ],
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SignInPrompt {
    pub url: String,
    pub code: String,
    pub external_provider: Option<ProviderId>,
}

fn sign_in_prompt(
    reply: StartSubscriptionResponse,
    external_provider: Option<ProviderId>,
) -> Result<SignInPrompt, String> {
    if reply.launch_official_app != external_provider.is_some() {
        return Err("Invalid subscription sign-in method".to_owned());
    }
    if external_provider.is_none() {
        let parsed = reqwest::Url::parse(&reply.verification_url)
            .map_err(|_| "Invalid sign-in URL".to_owned())?;
        if parsed.scheme() != "https" || parsed.host_str().is_none() {
            return Err("Invalid sign-in URL".to_owned());
        }
    } else if !reply.verification_url.is_empty() || !reply.user_code.is_empty() {
        return Err("Invalid official CLI sign-in response".to_owned());
    }
    Ok(SignInPrompt {
        url: reply.verification_url,
        code: reply.user_code,
        external_provider,
    })
}

pub(crate) enum Action {
    SetApiKey(ProviderId, String),
    RemoveApiKey(ProviderId),
    StartSubscription(ProviderId),
    ForgetSubscription(ProviderId),
}

fn control_token_path() -> Result<PathBuf, &'static str> {
    let root = if let Some(path) = std::env::var_os("BEALE_V2_HOME") {
        PathBuf::from(path)
    } else {
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .ok_or("Home directory is unavailable")?;
        PathBuf::from(home).join(".beale").join("v2")
    };
    Ok(root.join("app-server-control-token"))
}

fn token() -> Result<String, &'static str> {
    let value = std::fs::read_to_string(control_token_path()?)
        .map_err(|_| "App-server control token is unavailable")?;
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("App-server control token is invalid");
    }
    Ok(value)
}

fn url(addr: SocketAddr, path: &str) -> String {
    format!("http://{addr}{path}")
}

async fn verify_host(client: &Client, addr: SocketAddr, token: &str) -> Result<(), String> {
    let mut nonce = Vec::with_capacity(CONTROL_CHALLENGE_BYTES);
    nonce.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    nonce.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    let response = client
        .post(url(addr, AUTH_PROVE_PATH))
        .header(CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)
        .timeout(std::time::Duration::from_secs(3))
        .body(
            ControlChallengeRequest {
                nonce: nonce.clone(),
            }
            .encode_to_vec(),
        )
        .send()
        .await
        .map_err(|_| "Could not verify the local app-server".to_owned())?;
    if response.status() != StatusCode::OK
        || response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            != Some(PROTOBUF_CONTENT_TYPE)
    {
        return Err("Could not verify the local app-server".to_owned());
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|_| "Could not verify the local app-server".to_owned())?;
    if bytes.len() > 128 {
        return Err("Could not verify the local app-server".to_owned());
    }
    let reply = ControlChallengeResponse::decode(bytes)
        .map_err(|_| "Could not verify the local app-server".to_owned())?;
    if !valid_proof(token, &nonce, &reply.proof) {
        return Err("Could not verify the local app-server".to_owned());
    }
    Ok(())
}

fn valid_proof(token: &str, nonce: &[u8], proof: &[u8]) -> bool {
    let expected = control_proof(token, nonce);
    proof.len() == expected.len()
        && proof
            .iter()
            .zip(expected)
            .fold(0_u8, |diff, (a, b)| diff | (a ^ b))
            == 0
}

pub(crate) async fn authenticated_token(
    client: &Client,
    addr: SocketAddr,
) -> Result<String, String> {
    let token = token().map_err(str::to_owned)?;
    verify_host(client, addr, &token).await?;
    Ok(token)
}

pub(crate) async fn status(client: &Client, addr: SocketAddr) -> Result<AuthSnapshot, String> {
    let token = authenticated_token(client, addr).await?;
    let response = client
        .get(url(addr, AUTH_STATUS_PATH))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| "Could not reach the app-server".to_owned())?;
    if response.status() != StatusCode::OK
        || response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            != Some(PROTOBUF_CONTENT_TYPE)
    {
        return Err("App-server credential status is unavailable".to_owned());
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|_| "Could not read credential status".to_owned())?;
    if bytes.len() > 4096 {
        return Err("Credential status was too large".to_owned());
    }
    decode_status(&bytes)
}

fn decode_status(bytes: &[u8]) -> Result<AuthSnapshot, String> {
    let reply = ProviderAuthStatusResponse::decode(bytes)
        .map_err(|_| "Invalid credential status".to_owned())?;
    let mut result = std::array::from_fn(|_| AuthStatus::default());
    for provider in reply.providers {
        let index = match ProviderId::try_from(provider.provider) {
            Ok(ProviderId::Openai) => 0,
            Ok(ProviderId::Xai) => 1,
            Ok(ProviderId::Anthropic) => 2,
            Ok(ProviderId::Zai) => 3,
            Ok(ProviderId::Openrouter) => 4,
            _ => return Err("Unknown provider in credential status".to_owned()),
        };
        let source_priority = match AuthMethod::try_from(provider.source_priority) {
            Ok(method @ (AuthMethod::Subscription | AuthMethod::ApiKey)) => method,
            _ => return Err("Invalid source priority in credential status".to_owned()),
        };
        result[index] = AuthStatus {
            subscription: provider.subscription_configured,
            api_key: provider.api_key_configured,
            in_progress: provider.login_in_progress,
            error: provider.login_error.chars().take(160).collect(),
            source_priority,
        };
    }
    let lead = match ProviderId::try_from(reply.lead_provider) {
        Ok(ProviderId::Unspecified) => None,
        Ok(
            id @ (ProviderId::Openai
            | ProviderId::Xai
            | ProviderId::Anthropic
            | ProviderId::Zai
            | ProviderId::Openrouter
            | ProviderId::Custom),
        ) => Some(id),
        _ => return Err("Invalid lead provider in credential status".to_owned()),
    };
    if let Some(id) = lead {
        let index = match id {
            ProviderId::Openai => 0,
            ProviderId::Xai => 1,
            ProviderId::Anthropic => 2,
            ProviderId::Zai => 3,
            ProviderId::Openrouter => 4,
            ProviderId::Custom => {
                if reply.lead_custom_provider_id.is_empty() {
                    return Err("Custom lead provider requires its provider ID".to_owned());
                }
                usize::MAX
            }
            ProviderId::Unspecified => {
                return Err("Invalid lead provider in credential status".to_owned());
            }
        };
        if index != usize::MAX && !result[index].subscription && !result[index].api_key {
            return Err("Lead provider is not configured".to_owned());
        }
    }
    let security_mode = match DaybreakMode::try_from(reply.openai_daybreak_mode) {
        Ok(mode @ (DaybreakMode::None | DaybreakMode::Blue | DaybreakMode::Red)) => mode,
        _ => return Err("Invalid Daybreak mode in credential status".to_owned()),
    };
    let mut daybreak_modes = [DaybreakMode::None; 6];
    daybreak_modes[WorkspaceMode::Security as usize] = security_mode;
    for entry in &reply.openai_daybreak_modes {
        let research_mode = WorkspaceMode::try_from(entry.research_mode)
            .map_err(|_| "Invalid research mode in credential status".to_owned())?;
        let daybreak_mode = DaybreakMode::try_from(entry.daybreak_mode)
            .map_err(|_| "Invalid Daybreak mode in credential status".to_owned())?;
        if daybreak_mode == DaybreakMode::Unspecified {
            return Err("Invalid Daybreak mode in credential status".to_owned());
        }
        daybreak_modes[research_mode as usize] = daybreak_mode;
    }
    Ok(AuthSnapshot {
        providers: result,
        lead,
        lead_custom_provider_id: reply.lead_custom_provider_id,
        daybreak_mode: security_mode,
        daybreak_modes,
    })
}

pub(crate) async fn set_daybreak_mode(
    client: &Client,
    addr: SocketAddr,
    mode: DaybreakMode,
    research_mode: WorkspaceMode,
) -> Result<(), String> {
    if !matches!(
        mode,
        DaybreakMode::None | DaybreakMode::Blue | DaybreakMode::Red
    ) {
        return Err("Invalid Daybreak mode".to_owned());
    }
    let token = authenticated_token(client, addr).await?;
    let response = client
        .post(url(addr, DAYBREAK_MODE_PATH))
        .bearer_auth(token)
        .header(CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)
        .body(
            SetDaybreakModeRequest {
                mode: mode as i32,
                research_mode: research_mode as i32,
            }
            .encode_to_vec(),
        )
        .send()
        .await
        .map_err(|_| "Could not set Daybreak mode".to_owned())?;
    if response.status() != StatusCode::NO_CONTENT {
        return Err(format!(
            "Could not set Daybreak mode ({})",
            response.status()
        ));
    }
    Ok(())
}

pub(crate) async fn set_lead(
    client: &Client,
    addr: SocketAddr,
    provider: ProviderId,
    custom_provider_id: &str,
) -> Result<(), String> {
    let token = authenticated_token(client, addr).await?;
    let response = client
        .post(url(addr, LEAD_PROVIDER_PATH))
        .bearer_auth(token)
        .header(CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)
        .body(
            ProviderRequest {
                provider: provider as i32,
                custom_provider_id: custom_provider_id.to_owned(),
            }
            .encode_to_vec(),
        )
        .send()
        .await
        .map_err(|_| "Could not set lead provider".to_owned())?;
    if response.status() != StatusCode::NO_CONTENT {
        return Err(format!(
            "Could not set lead provider ({})",
            response.status()
        ));
    }
    Ok(())
}

pub(crate) async fn set_source_priority(
    client: &Client,
    addr: SocketAddr,
    provider: ProviderId,
    method: AuthMethod,
) -> Result<(), String> {
    let token = authenticated_token(client, addr).await?;
    let response = client
        .post(url(addr, SOURCE_PRIORITY_PATH))
        .bearer_auth(token)
        .header(CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)
        .body(
            SetSourcePriorityRequest {
                provider: provider as i32,
                method: method as i32,
            }
            .encode_to_vec(),
        )
        .send()
        .await
        .map_err(|_| "Could not set source priority".to_owned())?;
    if response.status() != StatusCode::NO_CONTENT {
        return Err(format!(
            "Could not set source priority ({})",
            response.status()
        ));
    }
    Ok(())
}

pub(crate) fn check_cli() -> std::process::ExitCode {
    let result = (|| {
        let addr = crate::connection::configured_addr()
            .map_err(|_| "Invalid local app-server address".to_owned())?;
        let client = crate::connection::http_client()
            .map_err(|_| "Could not initialize app-server connection".to_owned())?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Could not initialize app-server connection".to_owned())?;
        runtime.block_on(status(&client, addr))
    })();
    match result {
        Ok(snapshot) => {
            for (name, provider) in [
                ("OpenAI", &snapshot.providers[0]),
                ("xAI", &snapshot.providers[1]),
                ("Anthropic", &snapshot.providers[2]),
                ("Z.ai", &snapshot.providers[3]),
                ("OpenRouter", &snapshot.providers[4]),
            ] {
                println!(
                    "{name}: subscription={}, API key={}, sign-in={}",
                    if provider.subscription {
                        "configured"
                    } else {
                        "not configured"
                    },
                    if provider.api_key {
                        "configured"
                    } else {
                        "not configured"
                    },
                    if provider.in_progress {
                        "in progress"
                    } else {
                        "idle"
                    }
                );
            }
            println!(
                "Lead: {}",
                match snapshot.lead {
                    Some(ProviderId::Openai) => "OpenAI",
                    Some(ProviderId::Xai) => "xAI",
                    Some(ProviderId::Anthropic) => "Anthropic",
                    Some(ProviderId::Zai) => "Z.ai",
                    Some(ProviderId::Openrouter) => "OpenRouter",
                    _ => "None",
                }
            );
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            beale_host_log::error!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}

pub(crate) async fn perform(
    addr: SocketAddr,
    action: Action,
) -> Result<Option<SignInPrompt>, String> {
    let external_provider = match &action {
        Action::StartSubscription(
            provider @ (ProviderId::Openai | ProviderId::Anthropic | ProviderId::Zai),
        ) => Some(*provider),
        _ => None,
    };
    let client = Client::builder()
        .connect_timeout(std::time::Duration::from_secs(1))
        .timeout(std::time::Duration::from_secs(35))
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "Could not initialize app-server connection".to_owned())?;
    let token = authenticated_token(&client, addr).await?;
    let (path, body, remove) = match action {
        Action::SetApiKey(provider, api_key) => (
            AUTH_API_KEY_PATH,
            SetApiKeyRequest {
                provider: provider as i32,
                api_key,
            }
            .encode_to_vec(),
            false,
        ),
        Action::RemoveApiKey(provider) => (
            AUTH_API_KEY_PATH,
            ProviderRequest {
                provider: provider as i32,
                custom_provider_id: String::new(),
            }
            .encode_to_vec(),
            true,
        ),
        Action::StartSubscription(provider) => (
            AUTH_SUBSCRIPTION_START_PATH,
            ProviderRequest {
                provider: provider as i32,
                custom_provider_id: String::new(),
            }
            .encode_to_vec(),
            false,
        ),
        Action::ForgetSubscription(provider) => (
            AUTH_SUBSCRIPTION_FORGET_PATH,
            ProviderRequest {
                provider: provider as i32,
                custom_provider_id: String::new(),
            }
            .encode_to_vec(),
            false,
        ),
    };
    let request = if remove {
        client.delete(url(addr, path))
    } else {
        client.post(url(addr, path))
    };
    let response = request
        .bearer_auth(token)
        .header(CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)
        .body(body)
        .send()
        .await
        .map_err(|_| "Could not reach the app-server".to_owned())?;
    if !response.status().is_success() {
        return Err(format!(
            "App-server rejected the change ({})",
            response.status()
        ));
    }
    if path == AUTH_SUBSCRIPTION_START_PATH {
        if response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            != Some(PROTOBUF_CONTENT_TYPE)
        {
            return Err("Invalid sign-in response".to_owned());
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|_| "Could not read sign-in response".to_owned())?;
        if bytes.len() > 4096 {
            return Err("Sign-in response was too large".to_owned());
        }
        let reply = StartSubscriptionResponse::decode(bytes)
            .map_err(|_| "Invalid sign-in response".to_owned())?;
        return Ok(Some(sign_in_prompt(reply, external_provider)?));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_subscription_prompt_requires_official_launch_flag() {
        let reply = StartSubscriptionResponse {
            verification_url: String::new(),
            user_code: String::new(),
            launch_official_app: true,
        };
        assert_eq!(
            sign_in_prompt(reply.clone(), Some(ProviderId::Anthropic))
                .unwrap()
                .external_provider,
            Some(ProviderId::Anthropic)
        );
        assert_eq!(
            sign_in_prompt(reply.clone(), Some(ProviderId::Openai))
                .unwrap()
                .external_provider,
            Some(ProviderId::Openai)
        );
        assert!(sign_in_prompt(reply, None).is_err());
        let browser = StartSubscriptionResponse {
            verification_url: "https://example.test/authorize".into(),
            user_code: String::new(),
            launch_official_app: false,
        };
        assert!(sign_in_prompt(browser, Some(ProviderId::Zai)).is_err());
    }

    #[test]
    fn control_proof_rejects_wrong_host_token_or_nonce() {
        let nonce = [7_u8; CONTROL_CHALLENGE_BYTES];
        let proof = control_proof(&"ab".repeat(32), &nonce);
        assert!(valid_proof(&"ab".repeat(32), &nonce, &proof));
        assert!(!valid_proof(&"cd".repeat(32), &nonce, &proof));
        assert!(!valid_proof(
            &"ab".repeat(32),
            &[8_u8; CONTROL_CHALLENGE_BYTES],
            &proof
        ));
    }

    #[test]
    fn status_accepts_only_a_configured_lead() {
        let mut reply = ProviderAuthStatusResponse {
            providers: vec![beale_contracts::v1::ProviderAuthStatus {
                provider: ProviderId::Xai as i32,
                subscription_configured: true,
                api_key_configured: false,
                login_in_progress: false,
                login_error: String::new(),
                source_priority: AuthMethod::Subscription as i32,
            }],
            lead_provider: ProviderId::Xai as i32,
            lead_custom_provider_id: String::new(),
            openai_daybreak_mode: DaybreakMode::Blue as i32,
            openai_daybreak_modes: Vec::new(),
        };
        assert_eq!(
            decode_status(&reply.encode_to_vec()).unwrap().lead,
            Some(ProviderId::Xai)
        );
        assert_eq!(
            decode_status(&reply.encode_to_vec())
                .unwrap()
                .daybreak_modes[WorkspaceMode::History as usize],
            DaybreakMode::None
        );
        reply
            .openai_daybreak_modes
            .push(beale_contracts::v1::ResearchDaybreakMode {
                research_mode: WorkspaceMode::History as i32,
                daybreak_mode: DaybreakMode::Red as i32,
            });
        assert_eq!(
            decode_status(&reply.encode_to_vec())
                .unwrap()
                .daybreak_modes[WorkspaceMode::History as usize],
            DaybreakMode::Red
        );
        reply.lead_provider = ProviderId::Openai as i32;
        assert!(decode_status(&reply.encode_to_vec()).is_err());
        reply.lead_provider = ProviderId::Xai as i32;
        reply.providers[0].source_priority = AuthMethod::ApiKey as i32;
        assert_eq!(
            decode_status(&reply.encode_to_vec()).unwrap().providers[1].source_priority,
            AuthMethod::ApiKey
        );
        reply.providers[0].source_priority = AuthMethod::Unspecified as i32;
        assert!(decode_status(&reply.encode_to_vec()).is_err());
        reply.providers[0].source_priority = AuthMethod::Subscription as i32;
        reply.openai_daybreak_mode = DaybreakMode::Red as i32;
        assert_eq!(
            decode_status(&reply.encode_to_vec()).unwrap().daybreak_mode,
            DaybreakMode::Red
        );
        reply.openai_daybreak_mode = DaybreakMode::Unspecified as i32;
        assert!(decode_status(&reply.encode_to_vec()).is_err());
    }
}
