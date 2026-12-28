//! Shared import data and helpers for native Research Kits. Host policy and storage stay in the app-server.
use beale_contracts::{v1::WorkspaceImportResult, workspace_logo::SIDE};
use futures_util::StreamExt;
use serde_json::Value;
use std::io::Cursor;

/// Static program metadata used by the app-server catalog and policy snapshots.
pub struct ResearchKitDefinition {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub source_base_url: &'static str,
    pub policy_filename: &'static str,
    pub conflict_reason: &'static str,
    pub invalid_scope_message: &'static str,
    pub normalize_identifier: fn(&str) -> Result<String, String>,
}

/// Candidate import data. The host must validate surfaces before model review or persistence.
pub struct ResearchKitImport {
    pub result: WorkspaceImportResult,
    pub facts: Value,
    pub scope_count: usize,
    pub logo_url: String,
}

pub fn bounded_text(value: &str, max_bytes: usize) -> String {
    let end = value
        .char_indices()
        .map(|(index, character)| index + character.len_utf8())
        .take_while(|end| *end <= max_bytes)
        .last()
        .unwrap_or(0);
    value[..end].to_owned()
}

pub fn clean_public_text(value: &str) -> String {
    value
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|character| !character.is_control() || matches!(character, '\n' | '\t'))
        .collect::<String>()
        .trim()
        .to_owned()
}

/// A logo could not be retrieved or decoded within the import limits.
#[derive(Debug)]
pub struct LogoError;

pub async fn download_logo(
    client: &reqwest::Client,
    url: reqwest::Url,
) -> Result<Vec<u8>, LogoError> {
    const MAX_BYTES: usize = 8 * 1024 * 1024;
    let reply = client.get(url).send().await.map_err(|_| LogoError)?;
    if !reply.status().is_success()
        || reply
            .content_length()
            .is_some_and(|len| len > MAX_BYTES as u64)
    {
        return Err(LogoError);
    }
    let mut bytes = Vec::new();
    let mut stream = reply.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| LogoError)?;
        if bytes.len().saturating_add(chunk.len()) > MAX_BYTES {
            return Err(LogoError);
        }
        bytes.extend_from_slice(&chunk);
    }
    decode_logo(&bytes).map_err(|_| LogoError)
}

fn decode_logo(bytes: &[u8]) -> Result<Vec<u8>, ()> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| ())?;
    if !matches!(
        reader.format(),
        Some(image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP)
    ) {
        return Err(());
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().map_err(|_| ())?;
    let thumbnail = image.thumbnail(SIDE, SIDE).to_rgba8();
    let mut square = image::RgbaImage::new(SIDE, SIDE);
    image::imageops::overlay(
        &mut square,
        &thumbnail,
        i64::from((SIDE - thumbnail.width()) / 2),
        i64::from((SIDE - thumbnail.height()) / 2),
    );
    Ok(square.into_raw())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn program_logo_is_normalized_to_workspace_thumbnail() {
        let source = image::RgbaImage::from_pixel(128, 64, image::Rgba([20, 100, 200, 255]));
        let mut encoded = Cursor::new(Vec::new());
        source
            .write_to(&mut encoded, image::ImageFormat::Png)
            .unwrap();
        let logo = decode_logo(encoded.get_ref()).unwrap();
        assert_eq!(logo.len(), beale_contracts::workspace_logo::BYTE_LEN);
        assert_eq!(&logo[..4], &[0, 0, 0, 0]);
        assert_eq!(&logo[32 * 64 * 4..32 * 64 * 4 + 4], &[20, 100, 200, 255]);
        assert!(decode_logo(b"not an image").is_err());
    }
}
