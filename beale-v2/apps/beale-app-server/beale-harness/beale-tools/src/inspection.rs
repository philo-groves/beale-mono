//! Native file reads for reviewer context; never dispatches a research tool.
use anyhow::{Result, ensure};
use std::path::{Component, Path};
use tokio::io::AsyncReadExt;

pub const MAX_SOURCE_BYTES: usize = 8 * 1024 * 1024;

pub async fn read_source(workspace: &Path, private: &Path, path: &str) -> Result<String> {
    ensure!(
        !path.is_empty() && path.len() <= 4096 && !path.contains('\0'),
        "invalid inspection path"
    );
    let input = Path::new(path);
    ensure!(
        !input
            .components()
            .any(|part| matches!(part, Component::ParentDir)),
        "parent traversal is unavailable"
    );
    let workspace = tokio::fs::canonicalize(workspace).await?;
    let private = tokio::fs::canonicalize(private).await?;
    let path = tokio::fs::canonicalize(if input.is_absolute() {
        input.to_path_buf()
    } else {
        workspace.join(input)
    })
    .await?;
    ensure!(
        path.starts_with(&workspace) && !path.starts_with(&private),
        "inspection file is outside the execution workspace"
    );
    let mut options = tokio::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    options.custom_flags(libc::O_NONBLOCK);
    let file = options.open(path).await?;
    let metadata = file.metadata().await?;
    ensure!(
        metadata.is_file() && metadata.len() <= MAX_SOURCE_BYTES as u64,
        "inspection requires a bounded regular file"
    );
    let mut bytes = Vec::new();
    file.take(MAX_SOURCE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .await?;
    ensure!(
        bytes.len() <= MAX_SOURCE_BYTES,
        "inspection file grew beyond its size bound"
    );
    let text = String::from_utf8(bytes)?;
    ensure!(
        !text.contains('\0'),
        "inspection requires UTF-8 source text"
    );
    Ok(text)
}

/// Redaction must precede paging so two pages cannot reconstruct a host secret.
pub fn redacted_page(
    source: &str,
    offset: u64,
    limit: u32,
    redactor: &crate::Redactor,
) -> Result<serde_json::Value> {
    ensure!(
        source.len() <= MAX_SOURCE_BYTES && !source.contains('\0'),
        "invalid inspection source"
    );
    ensure!(
        offset <= MAX_SOURCE_BYTES as u64 && (1..=16_384).contains(&limit),
        "invalid inspection range"
    );
    let text = redactor.redact(source);
    let start = offset as usize;
    ensure!(
        start <= text.len() && text.is_char_boundary(start),
        "invalid inspection offset"
    );
    let mut end = (start + limit as usize).min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    ensure!(
        end > start || start == text.len(),
        "inspection range splits a UTF-8 character"
    );
    Ok(serde_json::json!({"content":&text[start..end], "next_offset":end, "eof":end == text.len()}))
}
