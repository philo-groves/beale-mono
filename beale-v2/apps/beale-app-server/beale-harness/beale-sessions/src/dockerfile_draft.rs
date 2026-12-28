use super::{SessionState, quick_chat};
use axum::{
    Json,
    body::{Body, Bytes},
    extract::State,
    http::{HeaderMap, StatusCode, header},
};
use beale_contracts::compute::{
    self, DockerfileDraftEvent, DockerfileDraftRequest, DockerfileDraftResponse,
    DockerfileRepairRequest, DockerfileRepairResponse,
};
use beale_providers::{
    InferenceRequest, OpenAiConnection, Provider, ProviderProgress, TextMessage, TextRole,
    ToolStepRequest,
};
use futures_util::stream as futures_stream;
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;
use tokio::sync::mpsc;

const SYSTEM: &str = "Write a Dockerfile for a Beale research container from the user's instructions. Return only Dockerfile text, without markdown or explanation. Include a FROM instruction. Linux images need Bash; Windows images need PowerShell. Include Python 3 and the requested research tools when appropriate. Prefer ordinary distribution package repositories and official release installation methods for requested tools. Do not invent container image references or add a tool-specific FROM stage unless the image is known to be publicly pullable. Do not guess release download asset names or URLs; use a documented installer or an exact verified release asset. No local files are included in the build context; multi-stage COPY --from is available. Do not include secrets, credentials, target data, or application-specific research content. The operator will review and edit this Dockerfile before it is saved and built.";
const REPAIR_SYSTEM: &str = "Repair the supplied generated Dockerfile using the sanitized build diagnostic. Return only complete Dockerfile text, without markdown or explanation. Preserve the requested runtime and tools. Change the smallest necessary part. Use package names and commands available for the base image. If an added FROM image cannot be pulled anonymously or its tag is missing, replace that stage with a supported package or official release installation method in the reachable base image. If a download returns HTTP 404 or 403, do not retry the same guessed asset URL; use the tool vendor's documented installer or an exact verified release asset. If verified GitHub release metadata is supplied, use its exact tag and asset names for the correct architecture. Do not invent another image reference or add registry credentials. No local files are included in the build context; multi-stage COPY --from is available. Do not add secrets, credentials, target data, or application-specific research content. The operator will review the repair before saving.";

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
}

fn github_release_reference(source: &str) -> Option<(String, String, Option<String>)> {
    source
        .split(|character: char| character.is_whitespace() || "\"'\\".contains(character))
        .filter_map(|token| reqwest::Url::parse(token).ok())
        .find_map(|url| {
            if url.scheme() != "https" || url.host_str() != Some("github.com") {
                return None;
            }
            let parts: Vec<_> = url.path_segments()?.collect();
            if parts.len() < 5 || parts[2] != "releases" {
                return None;
            }
            let valid = |part: &str| {
                !part.is_empty()
                    && part.len() <= 64
                    && part.chars().all(|character| {
                        character.is_ascii_alphanumeric() || "-_.".contains(character)
                    })
            };
            if !valid(parts[0]) || !valid(parts[1]) {
                return None;
            }
            let tag = if parts[3..5] == ["latest", "download"] {
                None
            } else if parts[3] == "download" && parts.len() >= 6 && valid(parts[4]) {
                Some(parts[4].to_owned())
            } else {
                return None;
            };
            Some((parts[0].to_owned(), parts[1].to_owned(), tag))
        })
}

async fn github_release_hint(source: &str, diagnostic: &str) -> Option<serde_json::Value> {
    if !diagnostic.contains("HTTP 404") {
        return None;
    }
    let (owner, repo, tag) = github_release_reference(source)?;
    let release_path = tag
        .as_ref()
        .map_or("latest".to_owned(), |tag| format!("tags/{tag}"));
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(6))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("Beale Dockerfile repair")
        .build()
        .ok()?;
    let mut response = client
        .get(format!(
            "https://api.github.com/repos/{owner}/{repo}/releases/{release_path}"
        ))
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if body.len() + chunk.len() > 256 * 1024 {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    let release: GithubRelease = serde_json::from_slice(&body).ok()?;
    let assets: Vec<_> = release
        .assets
        .into_iter()
        .filter_map(|asset| {
            (asset.name.len() <= 96
                && ![".sig", ".cert", ".asc", ".sha256", ".sha512"]
                    .iter()
                    .any(|suffix| asset.name.ends_with(suffix))
                && asset.name.chars().all(|character| {
                    character.is_ascii_alphanumeric() || "-_.".contains(character)
                }))
            .then_some(asset.name)
        })
        .take(40)
        .collect();
    if assets.is_empty()
        || release.tag_name.len() > 96
        || !release
            .tag_name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "-_.".contains(character))
    {
        return None;
    }
    Some(
        json!({ "repository": format!("{owner}/{repo}"), "tag": release.tag_name, "assets": assets }),
    )
}

fn valid_repair_request(request: &DockerfileRepairRequest) -> bool {
    !request.instructions.trim().is_empty()
        && request.instructions.len() <= compute::MAX_DOCKERFILE_INSTRUCTIONS_BYTES
        && !request.instructions.contains('\0')
        && compute::validate_dockerfile(&request.dockerfile).is_ok()
        && !request.diagnostic.trim().is_empty()
        && request.diagnostic.len() <= compute::MAX_DOCKERFILE_DIAGNOSTIC_BYTES
        && !request.diagnostic.contains('\0')
}

pub(super) async fn repair(
    State(state): State<SessionState>,
    headers: HeaderMap,
    Json(request): Json<DockerfileRepairRequest>,
) -> Result<Json<DockerfileRepairResponse>, StatusCode> {
    if !super::authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    if !valid_repair_request(&request) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let (provider, mode, model) = quick_chat::default_model(&state).await?;
    let release_assets = github_release_hint(&request.dockerfile, &request.diagnostic).await;
    let user = json!({
        "instructions": request.instructions,
        "dockerfile": request.dockerfile,
        "build_diagnostic": request.diagnostic,
        "verified_release_assets": release_assets,
    })
    .to_string();
    let result = tokio::time::timeout(
        Duration::from_secs(90),
        state.provider.infer(
            provider,
            mode,
            &InferenceRequest {
                model,
                research_mode: beale_contracts::workspace_mode::WorkspaceMode::Security,
                messages: vec![
                    TextMessage {
                        role: TextRole::System,
                        text: REPAIR_SYSTEM.into(),
                    },
                    TextMessage {
                        role: TextRole::User,
                        text: user,
                    },
                ],
            },
            &state.credentials,
        ),
    )
    .await
    .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?
    .map_err(|error| {
        beale_host_log::error!("Dockerfile repair inference failed: {error:#}");
        StatusCode::BAD_GATEWAY
    })?;
    let source = strip_fence(&result);
    compute::validate_dockerfile(&source).map_err(|_| StatusCode::BAD_GATEWAY)?;
    if source == request.dockerfile {
        return Err(StatusCode::CONFLICT);
    }
    Ok(Json(DockerfileRepairResponse { dockerfile: source }))
}

pub(super) async fn draft(
    State(state): State<SessionState>,
    headers: HeaderMap,
    Json(request): Json<DockerfileDraftRequest>,
) -> Result<Json<DockerfileDraftResponse>, StatusCode> {
    if !super::authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let instructions = request.instructions.trim();
    if instructions.is_empty()
        || instructions.len() > compute::MAX_DOCKERFILE_INSTRUCTIONS_BYTES
        || instructions.contains('\0')
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let (provider, mode, model) = quick_chat::default_model(&state).await?;
    let result = tokio::time::timeout(
        Duration::from_secs(90),
        state.provider.infer(
            provider,
            mode,
            &InferenceRequest {
                model,
                research_mode: beale_contracts::workspace_mode::WorkspaceMode::Security,
                messages: vec![
                    TextMessage {
                        role: TextRole::System,
                        text: SYSTEM.into(),
                    },
                    TextMessage {
                        role: TextRole::User,
                        text: instructions.into(),
                    },
                ],
            },
            &state.credentials,
        ),
    )
    .await
    .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?
    .map_err(|error| {
        beale_host_log::error!("Dockerfile draft inference failed: {error:#}");
        StatusCode::BAD_GATEWAY
    })?;
    let source = strip_fence(&result);
    compute::validate_dockerfile(&source).map_err(|_| StatusCode::BAD_GATEWAY)?;
    Ok(Json(DockerfileDraftResponse { dockerfile: source }))
}

pub(super) async fn stream(
    State(state): State<SessionState>,
    headers: HeaderMap,
    Json(request): Json<DockerfileDraftRequest>,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if !super::authorized(&headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let instructions = request.instructions.trim();
    if instructions.is_empty()
        || instructions.len() > compute::MAX_DOCKERFILE_INSTRUCTIONS_BYTES
        || instructions.contains('\0')
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let (provider, mode, model) = quick_chat::default_model(&state).await?;
    let (tx, rx) = mpsc::channel(32);
    let instructions = instructions.to_owned();
    tokio::spawn(async move {
        let result = run_stream(&state, &instructions, &model, provider, mode, &tx).await;
        let final_event = match result {
            Ok(dockerfile) => DockerfileDraftEvent::Completed { dockerfile },
            Err(message) => DockerfileDraftEvent::Failed { message },
        };
        let _ = tx.send(final_event).await;
    });
    let frames = futures_stream::unfold((rx, false), |(mut rx, finished)| async move {
        if finished {
            return None;
        }
        while let Some(event) = rx.recv().await {
            let terminal = matches!(
                event,
                DockerfileDraftEvent::Completed { .. } | DockerfileDraftEvent::Failed { .. }
            );
            if let Ok(mut encoded) = serde_json::to_vec(&event) {
                encoded.push(b'\n');
                return Some((
                    Ok::<Bytes, std::io::Error>(Bytes::from(encoded)),
                    (rx, terminal),
                ));
            }
        }
        None
    });
    Ok((
        [(
            header::CONTENT_TYPE,
            compute::DOCKERFILE_DRAFT_STREAM_CONTENT_TYPE,
        )],
        Body::from_stream(frames),
    ))
}

async fn run_stream(
    state: &SessionState,
    instructions: &str,
    model: &str,
    provider: Provider,
    mode: beale_providers::AuthMode,
    tx: &mpsc::Sender<DockerfileDraftEvent>,
) -> Result<String, String> {
    let _ = tx
        .send(DockerfileDraftEvent::Progress {
            text: "Drafting Dockerfile with the default model…".into(),
        })
        .await;
    let mut input = vec![json!({"role":"user","content":instructions})];
    if provider != Provider::OpenAi {
        input.insert(0, json!({"role":"system","content":SYSTEM}));
    }
    let (progress_tx, mut progress_rx) = mpsc::channel(32);
    let outbound = tx.clone();
    let forward = tokio::spawn(async move {
        let mut reasoning_streamed = false;
        let mut draft_streamed = false;
        while let Some(progress) = progress_rx.recv().await {
            let event = match progress {
                ProviderProgress::ReasoningDelta(text, (output_index, summary_index)) => {
                    reasoning_streamed = true;
                    DockerfileDraftEvent::ReasoningDelta {
                        text: text.chars().take(4096).collect(),
                        output_index,
                        summary_index,
                    }
                }
                ProviderProgress::MessageDelta(text) => {
                    draft_streamed = true;
                    DockerfileDraftEvent::DraftDelta {
                        text: text.chars().take(4096).collect(),
                    }
                }
            };
            if outbound.send(event).await.is_err() {
                break;
            }
        }
        (reasoning_streamed, draft_streamed)
    });
    let request = ToolStepRequest {
        response_schema: None,
        context_usage: None,
        model,
        input: &[],
        tools: &[],
        instructions: (provider == Provider::OpenAi).then_some(SYSTEM),
        reasoning_effort: None,
        workspace_root: None,
        research_mode: beale_contracts::workspace_mode::WorkspaceMode::Security,
    };
    let mut connection = OpenAiConnection::default();
    let call = async {
        for _ in 0..8 {
            let request = ToolStepRequest {
                input: &input,
                ..request
            };
            let step = if provider == Provider::OpenAi {
                state
                    .provider
                    .openai_tool_step(
                        mode,
                        request,
                        &state.credentials,
                        Some(&progress_tx),
                        &mut connection,
                    )
                    .await
            } else {
                state
                    .provider
                    .tool_step(
                        provider,
                        mode,
                        request,
                        &state.credentials,
                        Some(&progress_tx),
                    )
                    .await
            }?;
            if let Some(compacted) = step.compacted_input {
                input = compacted;
            } else {
                return Ok(step);
            }
        }
        anyhow::bail!("Backend context compaction did not converge")
    };
    let result = tokio::select! {
        result = tokio::time::timeout(Duration::from_secs(90), call) => result,
        _ = tx.closed() => return Err("Dockerfile draft canceled.".into()),
    };
    drop(progress_tx);
    let (reasoning_streamed, draft_streamed) = forward.await.unwrap_or((false, false));
    let step = result
        .map_err(|_| "Dockerfile generation timed out.".to_owned())?
        .map_err(|error| {
            beale_host_log::error!("Dockerfile draft inference failed: {error:#}");
            "Could not draft a Dockerfile. Check the default model and instructions.".to_owned()
        })?;
    if !step.calls.is_empty() {
        return Err("The model returned an unexpected tool call.".into());
    }
    if !reasoning_streamed {
        for text in step.reasoning_summaries {
            if !text.trim().is_empty() {
                let _ = tx
                    .send(DockerfileDraftEvent::ReasoningDelta {
                        text: text.chars().take(4096).collect(),
                        output_index: 0,
                        summary_index: 0,
                    })
                    .await;
            }
        }
    }
    if !draft_streamed && !step.text.is_empty() {
        let _ = tx
            .send(DockerfileDraftEvent::DraftDelta {
                text: step
                    .text
                    .chars()
                    .take(compute::MAX_DOCKERFILE_BYTES + 4096)
                    .collect(),
            })
            .await;
    }
    let source = strip_fence(&step.text);
    compute::validate_dockerfile(&source).map_err(|_| {
        "The model returned an invalid Dockerfile. Revise the instructions and try again."
            .to_owned()
    })?;
    Ok(source)
}

fn strip_fence(result: &str) -> String {
    let trimmed = result.trim();
    if let Some(rest) = trimmed.strip_prefix("```")
        && let Some((_, body)) = rest.split_once('\n')
        && let Some(body) = body.strip_suffix("```")
    {
        return body.trim().to_owned();
    }
    trimmed.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_only_an_outer_fence() {
        assert_eq!(
            strip_fence("```Dockerfile\nFROM example:1\n```"),
            "FROM example:1"
        );
        assert_eq!(
            strip_fence("FROM example:1\nRUN echo example"),
            "FROM example:1\nRUN echo example"
        );
    }

    #[test]
    fn github_release_lookup_accepts_only_public_asset_urls() {
        let source = "FROM example.test/base:1\nRUN curl -fsSL \"https://github.com/example-org/example-repository/releases/latest/download/tool_${arch}\" -o /usr/local/bin/tool";
        assert_eq!(
            github_release_reference(source),
            Some(("example-org".into(), "example-repository".into(), None))
        );
        assert_eq!(
            github_release_reference(
                "RUN curl https://github.com/example-org/example-repository/releases/download/v1.2.3/tool"
            ),
            Some((
                "example-org".into(),
                "example-repository".into(),
                Some("v1.2.3".into())
            ))
        );
        assert!(github_release_reference("RUN curl https://example.test/tool").is_none());
        assert!(github_release_reference("RUN curl http://github.com/example-org/example-repository/releases/latest/download/tool").is_none());
        assert!(github_release_reference("RUN curl https://github.com/invalid%2fowner/example-repository/releases/latest/download/tool").is_none());
    }

    #[test]
    fn repair_request_requires_bounded_source_and_diagnostic() {
        let mut request = DockerfileRepairRequest {
            instructions: "Install example tools".into(),
            dockerfile: "FROM example.test/base:1\nRUN echo example".into(),
            diagnostic: "Dockerfile line 2. Build step exit code 1.".into(),
        };
        assert!(valid_repair_request(&request));
        request.diagnostic = "x".repeat(compute::MAX_DOCKERFILE_DIAGNOSTIC_BYTES + 1);
        assert!(!valid_repair_request(&request));
        request.diagnostic = "Build step failed.".into();
        request.dockerfile.clear();
        assert!(!valid_repair_request(&request));
    }
}
