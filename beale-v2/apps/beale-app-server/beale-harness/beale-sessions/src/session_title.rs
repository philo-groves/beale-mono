use crate::recovery::Recovery;
use beale_providers::{
    AuthMode, CredentialStore, InferenceRequest, Provider, ProviderClient, TextMessage, TextRole,
    mode_name, provider_name,
};
use std::{sync::Arc, time::Duration};

const TITLE_INSTRUCTIONS: &str = "Create a short title for a Beale research session from the user's prompt. Return only a plain-text title of 3 to 6 words. Preserve important subject, component, and feature names. Do not use quotes, markdown, a trailing period, or generic wording such as Research Session.";
const TITLE_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_TITLE_PROMPT_CHARS: usize = 16_000;

pub(super) struct TitleRequest {
    pub client: Arc<ProviderClient>,
    pub credentials: Arc<CredentialStore>,
    pub provider: Provider,
    pub mode: AuthMode,
    pub model: String,
    pub research_mode: beale_contracts::workspace_mode::WorkspaceMode,
    pub prompt: String,
    pub recovery: Recovery,
    pub session_id: String,
}

pub(super) async fn generate_and_seed(request: TitleRequest) -> Option<String> {
    let TitleRequest {
        client,
        credentials,
        provider,
        mode,
        model,
        research_mode,
        prompt,
        recovery,
        session_id,
    } = request;
    let title = generate(
        client,
        credentials,
        provider,
        mode,
        model,
        prompt,
        research_mode,
    )
    .await;
    if let Some(title) = &title {
        let _ = recovery.update_seed_title(&session_id, title);
    }
    title
}

async fn generate(
    client: Arc<ProviderClient>,
    credentials: Arc<CredentialStore>,
    provider: Provider,
    mode: AuthMode,
    model: String,
    prompt: String,
    research_mode: beale_contracts::workspace_mode::WorkspaceMode,
) -> Option<String> {
    let bounded_prompt: String = prompt.chars().take(MAX_TITLE_PROMPT_CHARS).collect();
    let model = title_model(&credentials, provider, mode, model);
    let request = InferenceRequest {
        model,
        research_mode,
        messages: vec![
            TextMessage {
                role: TextRole::System,
                text: TITLE_INSTRUCTIONS.to_owned(),
            },
            TextMessage {
                role: TextRole::User,
                text: bounded_prompt,
            },
        ],
    };
    let response = tokio::time::timeout(
        TITLE_TIMEOUT,
        client.infer(provider, mode, &request, &credentials),
    )
    .await
    .ok()?
    .ok()?;
    normalize(&response)
}

fn title_model(
    credentials: &CredentialStore,
    provider: Provider,
    mode: AuthMode,
    selected: String,
) -> String {
    credentials
        .load_model_defaults(provider_name(provider), mode_name(mode))
        .ok()
        .flatten()
        .map(|defaults| defaults.small)
        .filter(|small| !small.is_empty())
        .unwrap_or(selected)
}

fn normalize(response: &str) -> Option<String> {
    let first = response
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("```"))?;
    let first = first.trim_start_matches('#').trim();
    let first = first
        .strip_prefix("Session Title:")
        .or_else(|| first.strip_prefix("Title:"))
        .unwrap_or(first)
        .trim();
    let first = first.trim_matches(|ch: char| {
        matches!(
            ch,
            '"' | '\'' | '`' | '*' | '.' | '!' | '?' | '“' | '”' | '‘' | '’'
        )
    });
    let title = first
        .split_whitespace()
        .take(6)
        .collect::<Vec<_>>()
        .join(" ");
    let title: String = title
        .chars()
        .filter(|ch| !ch.is_control())
        .take(80)
        .collect();
    let title = title.trim().trim_end_matches(['.', '!', '?']);
    (title.split_whitespace().count() >= 2
        && !matches!(
            title.to_ascii_lowercase().as_str(),
            "research session" | "new session"
        ))
    .then(|| title.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use beale_providers::ModelDefaults;

    #[test]
    fn normalizes_short_model_titles() {
        assert_eq!(
            normalize("Title: **Example Module Boundary Review.**\nExplanation"),
            Some("Example Module Boundary Review".to_owned())
        );
        assert_eq!(
            normalize("# Compare Example Parser and Storage Roles Across Boundaries"),
            Some("Compare Example Parser and Storage Roles".to_owned())
        );
    }

    #[test]
    fn rejects_empty_or_generic_model_output() {
        assert_eq!(normalize("\n  \n"), None);
        assert_eq!(normalize("Research"), None);
        assert_eq!(normalize("Research Session"), None);
    }

    #[test]
    fn configured_small_model_names_the_session() {
        let root = std::env::temp_dir().join(format!(
            "beale-title-model-example-{}",
            uuid::Uuid::new_v4()
        ));
        let credentials = CredentialStore::at(root.clone());
        credentials
            .save_model_defaults(
                "openai",
                "api-key",
                &ModelDefaults {
                    lead: "example-lead".into(),
                    small: "example-small".into(),
                },
            )
            .unwrap();
        assert_eq!(
            title_model(
                &credentials,
                Provider::OpenAi,
                AuthMode::ApiKey,
                "example-selected".into()
            ),
            "example-small"
        );
        assert_eq!(
            title_model(
                &credentials,
                Provider::Anthropic,
                AuthMode::ApiKey,
                "example-selected".into()
            ),
            "example-selected"
        );
        drop(credentials);
        std::fs::remove_dir_all(root).unwrap();
    }
}
