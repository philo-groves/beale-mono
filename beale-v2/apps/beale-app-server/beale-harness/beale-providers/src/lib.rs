//! Host-only provider adapters. Credentials never enter client contracts.

mod codex;
mod credentials;
mod models;
mod oauth;
pub mod subscription;
pub mod usage;
mod wire;

pub use codex::configured as codex_configured;
pub use credentials::{CredentialStore, ModelDefaults, OAuthCredential, VmGuestCredential};
pub use custom::{CustomProvider, qualified_model, split_qualified_model, valid_custom_id};
pub use models::{ModelCatalog, ModelEntry, mode_name, provider_name};
pub use oauth::{OAuthRefreshError, login_xai, login_xai_with_prompt};
pub use wire::{
    AuthMode, InferenceRequest, OpenAiConnection, Provider, ProviderClient, ProviderProgress,
    ProviderStep, ResponseSchema, TextMessage, TextRole, TokenUsage, ToolCall, ToolStepRequest,
    input_messages, message_format, provider_error_daybreak_mismatch, provider_error_message,
    provider_error_prompt_rejected, provider_error_rate_limited, provider_error_retryable,
    provider_error_safeguard, tool_output,
};
pub mod custom;
