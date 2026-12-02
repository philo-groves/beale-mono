//! Validated plugin tool invocation.
use serde::{Deserialize, Serialize};
use serde_json::Value;
const MAX_DOCUMENT_BYTES: usize = 1_048_576;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Invocation {
    pub plugin: String,
    pub server: String,
    pub tool: String,
    pub arguments: Value,
}

impl Invocation {
    pub fn validate(&self) -> Result<(), &'static str> {
        if [&self.plugin, &self.server, &self.tool].iter().any(|name| {
            name.trim().is_empty() || name.len() > 128 || name.chars().any(char::is_control)
        }) || !self.arguments.is_object()
            || serde_json::to_vec(self).map_or(true, |v| v.len() > MAX_DOCUMENT_BYTES / 2)
        {
            return Err("invalid plugin invocation");
        }
        Ok(())
    }
}

/// Portable model-readable plugin files. MCP launch configuration is excluded.
pub const MAX_RESOURCE_BYTES: u64 = 8_000_000;

pub const MAX_BUNDLE_BYTES: u64 = 64_000_000;

pub const MAX_BUNDLE_FILES: usize = 4_096;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceFile {
    pub path: String,
    pub sha256: String,
    pub size: u64,
    pub executable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceManifest {
    pub plugin: String,
    pub has_tools: bool,
    pub files: Vec<ResourceFile>,
}

/// Reject aliases and unsupported names before a bundle reaches any filesystem.
pub fn resource_path(path: &str) -> bool {
    if path.len() > 512 || !relative_path(path) {
        return false;
    }
    let parts: Vec<_> = path.split('/').collect();
    if parts.iter().any(|part| !portable_component(part)) {
        return false;
    }
    path == "PLUGIN.md"
        || (parts.len() >= 3
            && parts[0] == "skills"
            && ((parts.len() == 3 && parts[2] == "SKILL.md")
                || (parts.len() >= 4 && matches!(parts[2], "scripts" | "references" | "assets"))))
}

pub(crate) fn portable_component(part: &str) -> bool {
    let stem = part
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    !(part.ends_with([' ', '.'])
        || part.contains(['<', '>', '|', '"', '*', '?'])
        || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(
                stem.get(3..),
                Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
            )))
}

impl ResourceManifest {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.plugin.is_empty()
            || self.plugin.len() > 64
            || !self
                .plugin
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.'))
            || !self.plugin.as_bytes()[0].is_ascii_alphanumeric()
            || !self.plugin.as_bytes()[self.plugin.len() - 1].is_ascii_alphanumeric()
            || self.plugin.contains("..")
            || self.plugin.contains("--")
            || !portable_component(&self.plugin)
            || self.files.is_empty()
            || self.files.len() > MAX_BUNDLE_FILES
            || serde_json::to_vec(self).map_or(true, |v| v.len() > MAX_DOCUMENT_BYTES / 2)
        {
            return Err("invalid plugin resource manifest");
        }
        let mut paths = std::collections::HashSet::new();
        let mut previous = "";
        let mut prefixes = std::collections::HashMap::new();
        let mut total = 0u64;
        for file in &self.files {
            if !resource_path(&file.path)
                || !digest(&file.sha256)
                || file.size > MAX_RESOURCE_BYTES
                || file.path.as_str() <= previous
                || !paths.insert(file.path.to_lowercase())
            {
                return Err("invalid plugin resource file");
            }
            let mut prefix = String::new();
            for part in file.path.split('/') {
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(part);
                if let Some(old) = prefixes.insert(prefix.to_lowercase(), prefix.clone())
                    && old != prefix
                {
                    return Err("plugin resource directory alias");
                }
            }
            previous = &file.path;
            total = total
                .checked_add(file.size)
                .ok_or("plugin bundle size overflow")?;
        }
        if total > MAX_BUNDLE_BYTES
            || !paths.contains("plugin.md")
            || paths.iter().filter(|p| p.starts_with("skills/")).any(|p| {
                let skill = p.split('/').nth(1).unwrap_or_default();
                !paths.contains(&format!("skills/{skill}/skill.md"))
            })
            || paths.iter().any(|path| {
                path.split('/')
                    .scan(String::new(), |prefix, part| {
                        if !prefix.is_empty() {
                            prefix.push('/');
                        }
                        prefix.push_str(part);
                        Some(prefix.clone())
                    })
                    .any(|prefix| prefix != *path && paths.contains(&prefix))
            })
        {
            return Err("invalid plugin resource bundle");
        }
        Ok(())
    }
}

/// Portable boundary used before touching a destination. Native adapters may be stricter.
pub fn relative_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 4096
        && !path.contains(['\\', ':', '\0'])
        && path
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != ".." && !p.chars().any(char::is_control))
}

pub fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
