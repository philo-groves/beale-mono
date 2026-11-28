//! Host-owned custom Swarm templates. Scan creation snapshots the selected definition.

use beale_contracts::v1::SwarmTemplate;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const MAX_FILES: usize = 64;
const MAX_TEMPLATE_BYTES: u64 = 16_384;
/// Directory entries inspected per load, so a huge directory stays cheap.
const MAX_ENTRIES: usize = 4096;

/// Lists at most `MAX_FILES` regular `.json` files of at most
/// `MAX_TEMPLATE_BYTES`, chosen by path order after filtering, so other
/// entries never take a slot.
fn template_paths(directory: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut paths = entries
        .take(MAX_ENTRIES)
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
                && fs::symlink_metadata(path)
                    .is_ok_and(|meta| meta.is_file() && meta.len() <= MAX_TEMPLATE_BYTES)
        })
        .collect::<Vec<_>>();
    paths.sort();
    paths.truncate(MAX_FILES);
    paths
}

/// Reads at most `MAX_TEMPLATE_BYTES`, even if the file grew or was replaced
/// after it was listed. A larger or non-regular file is skipped.
fn read_template(path: &Path) -> Option<String> {
    let file = fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut raw = String::new();
    file.take(MAX_TEMPLATE_BYTES + 1)
        .read_to_string(&mut raw)
        .ok()?;
    u64::try_from(raw.len())
        .is_ok_and(|len| len <= MAX_TEMPLATE_BYTES)
        .then_some(raw)
}

pub(super) fn load(root: &Path) -> Vec<SwarmTemplate> {
    let directory = root.join("swarm-templates");
    if !directory.is_dir()
        || fs::symlink_metadata(&directory).is_ok_and(|meta| meta.file_type().is_symlink())
    {
        return Vec::new();
    }
    let mut templates = Vec::new();
    for path in template_paths(&directory) {
        let Some(definition_json) = read_template(&path) else {
            continue;
        };
        let Ok(id) = beale_swarms::register_template(&definition_json) else {
            continue;
        };
        let Some(swarm) = beale_swarms::swarm_definition(&id) else {
            continue;
        };
        templates.push(SwarmTemplate {
            id,
            name: swarm.name.to_owned(),
            definition_json,
        });
    }
    templates.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    templates
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_entries_never_take_template_slots_and_reads_are_bounded() {
        let root = std::env::temp_dir().join(format!(
            "beale-swarm-template-slots-{}",
            uuid::Uuid::new_v4()
        ));
        let directory = root.join("swarm-templates");
        fs::create_dir_all(&directory).unwrap();
        // Entries that sort before the template: directories, other
        // extensions, and an oversized JSON file.
        for index in 0..(MAX_FILES + 8) {
            fs::create_dir_all(directory.join(format!("a-directory-{index:03}.json"))).unwrap();
            fs::write(
                directory.join(format!("b-notes-{index:03}.txt")),
                "synthetic",
            )
            .unwrap();
        }
        fs::write(
            directory.join("c-oversized.json"),
            "x".repeat(usize::try_from(MAX_TEMPLATE_BYTES).unwrap() + 1),
        )
        .unwrap();
        let raw = include_str!(
            "../../../../../extensions/features/beale-swarms/examples/example-review.json"
        );
        fs::write(directory.join("z-example.json"), raw).unwrap();
        let loaded = load(&root);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].definition_json, raw);
        assert_eq!(
            template_paths(&directory),
            vec![directory.join("z-example.json")]
        );
        assert!(read_template(&directory.join("c-oversized.json")).is_none());
        assert_eq!(
            read_template(&directory.join("z-example.json")).as_deref(),
            Some(raw)
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn catalog_edits_get_new_ids_without_changing_saved_snapshots() {
        let root = std::env::temp_dir().join(format!(
            "beale-swarm-template-test-{}",
            uuid::Uuid::new_v4()
        ));
        let directory = root.join("swarm-templates");
        fs::create_dir_all(&directory).unwrap();
        let raw = include_str!(
            "../../../../../extensions/features/beale-swarms/examples/example-review.json"
        );
        fs::write(directory.join("example.json"), raw).unwrap();
        fs::write(directory.join("invalid.json"), "{}").unwrap();
        let mut workerless = beale_swarms::BASIC_SWARM.snapshot.workflow().unwrap();
        workerless
            .nodes
            .retain(|node| node.role != beale_contracts::swarms::Role::Worker);
        workerless.delegation.retain(|edge| edge.parent == "leader");
        fs::write(
            directory.join("workerless.json"),
            serde_json::to_string(&workerless).unwrap(),
        )
        .unwrap();
        let first = load(&root);
        assert_eq!(first.len(), 1);
        let saved = beale_swarms::template_snapshot(&first[0].id).unwrap();
        let mut edited: serde_json::Value = serde_json::from_str(raw).unwrap();
        edited["name"] = serde_json::json!("Updated Example");
        fs::write(directory.join("example.json"), edited.to_string()).unwrap();
        let second = load(&root);
        assert_eq!(second.len(), 1);
        assert_ne!(first[0].id, second[0].id);
        assert_eq!(
            beale_swarms::restore_snapshot(&saved).unwrap().id,
            first[0].id
        );
        assert_eq!(
            beale_swarms::template_snapshot(&first[0].id).unwrap(),
            saved
        );
        let _ = fs::remove_dir_all(root);
    }
}
