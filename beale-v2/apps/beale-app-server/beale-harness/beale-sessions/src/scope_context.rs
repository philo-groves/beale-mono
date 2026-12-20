//! Lossless scope encoding for maps with many repeated locator prefixes.
//! This changes presentation only; no record is selected, omitted or authorized.
use beale_contracts::v1::WorkspaceSurface;
use std::collections::{BTreeMap, HashMap};

type GroupKey = (String, String, String, usize);
type Records = Vec<(String, String)>;

pub(super) fn compact(surfaces: &[WorkspaceSurface]) -> String {
    let mut counts = HashMap::<&str, usize>::new();
    for surface in surfaces {
        if let Some(locator) = surface.definition.as_ref().and_then(|d| d.locator.as_ref()) {
            for (index, character) in locator.value.char_indices() {
                if character == '/' {
                    *counts.entry(&locator.value[..index + 1]).or_default() += 1;
                }
            }
        }
    }
    let mut paths: Vec<_> = counts
        .into_iter()
        .filter(|(_, count)| *count > 1)
        .map(|(path, _)| path)
        .collect();
    paths.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
    let mut prefix_ids = HashMap::from([("", 0usize)]);
    let mut prefixes = vec![(None, String::new())];
    for path in paths {
        let parent = path
            .char_indices()
            .rev()
            .filter(|(_, c)| *c == '/')
            .map(|(i, _)| &path[..i + 1])
            .find(|p| *p != path && prefix_ids.contains_key(p))
            .unwrap_or("");
        let parent_id = prefix_ids[parent];
        prefix_ids.insert(path, prefixes.len());
        prefixes.push((Some(parent_id), path[parent.len()..].to_owned()));
    }
    let mut groups = BTreeMap::<GroupKey, Records>::new();
    let mut missing = Vec::new();
    for surface in surfaces {
        let Some(definition) = &surface.definition else {
            missing.push(surface.id.clone());
            continue;
        };
        let locator = definition.locator.as_ref().map_or("", |l| l.value.as_str());
        let prefix = locator
            .char_indices()
            .rev()
            .filter(|(_, c)| *c == '/')
            .map(|(i, _)| &locator[..i + 1])
            .find(|p| prefix_ids.contains_key(p))
            .unwrap_or("");
        groups
            .entry((
                if definition.scope == 1 {
                    "in_scope"
                } else {
                    "out_of_scope"
                }
                .into(),
                super::scope_state_name(definition.scope_state).into(),
                definition.type_id.clone(),
                prefix_ids[prefix],
            ))
            .or_default()
            .push((surface.id.clone(), locator[prefix.len()..].into()));
    }
    let mut classes = Vec::new();
    let mut class_ids = BTreeMap::new();
    let groups: Vec<_> = groups
        .into_iter()
        .map(|((scope, state, kind, prefix), records)| {
            let class = (scope, state, kind);
            let class_id = *class_ids.entry(class.clone()).or_insert_with(|| {
                let index = classes.len();
                classes.push(class);
                index
            });
            (class_id, prefix, records)
        })
        .collect();
    let data = serde_json::json!({"prefixes":prefixes,"classes":classes,"groups":groups,"missing_definitions":missing});
    format!(
        "Complete recorded surface scope, losslessly prefix-encoded JSON. Each prefixes[index] is [parent_index, literal_suffix]; null parent means the empty root. Expand a prefix by concatenating its parent's expansion and its suffix. Each classes[index] is [scope, scope_state, type_id]. Each group is [class_index, prefix_index, records]. Each record is [surface_id, literal_locator_suffix]; its full locator is the expanded group prefix plus that suffix, without normalization or inserted separators. All records are included; groups and prefixes are compression only, not containment or inherited authorization. Missing definitions grant no authorization.\n{data}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use beale_contracts::v1::{SurfaceDefinition, SurfaceLocator};

    #[test]
    fn compact_scope_round_trips_every_record_and_is_deterministic() {
        let surfaces: Vec<_> = (1..=beale_contracts::MAX_WORKSPACE_SURFACES)
            .map(|i| WorkspaceSurface {
                id: format!("S{i}"),
                definition: Some(SurfaceDefinition {
                    type_id: "binary".into(),
                    scope: if i % 2 == 0 { 2 } else { 1 },
                    scope_state: (i % 3) as i32,
                    locator: Some(SurfaceLocator {
                        kind: "artifact".into(),
                        value: format!("/example/é/component-group-{}/image-{i}", i % 100),
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .chain([WorkspaceSurface {
                id: "S99999".into(),
                ..Default::default()
            }])
            .collect();
        let encoded = compact(&surfaces);
        assert_eq!(encoded, compact(&surfaces));
        assert!(
            serde_json::json!({"context":encoded}).to_string().len()
                < beale_safety::MAX_REVIEW_INPUT_BYTES
        );
        let data: serde_json::Value =
            serde_json::from_str(encoded.split_once('\n').unwrap().1).unwrap();
        let mut prefixes = Vec::<String>::new();
        for prefix in data["prefixes"].as_array().unwrap() {
            let parent = prefix[0]
                .as_u64()
                .map_or("", |i| prefixes[i as usize].as_str());
            prefixes.push(format!("{parent}{}", prefix[1].as_str().unwrap()));
        }
        let mut records = BTreeMap::new();
        for group in data["groups"].as_array().unwrap() {
            let class = &data["classes"][group[0].as_u64().unwrap() as usize];
            let prefix = &prefixes[group[1].as_u64().unwrap() as usize];
            for record in group[2].as_array().unwrap() {
                assert!(
                    records
                        .insert(
                            record[0].as_str().unwrap(),
                            (
                                class[0].as_str().unwrap(),
                                class[1].as_str().unwrap(),
                                class[2].as_str().unwrap(),
                                format!("{prefix}{}", record[1].as_str().unwrap()),
                            )
                        )
                        .is_none()
                );
            }
        }
        for surface in &surfaces[..surfaces.len() - 1] {
            let d = surface.definition.as_ref().unwrap();
            let row = &records[surface.id.as_str()];
            assert_eq!(
                row.0,
                if d.scope == 1 {
                    "in_scope"
                } else {
                    "out_of_scope"
                }
            );
            assert_eq!(row.1, super::super::scope_state_name(d.scope_state));
            assert_eq!(row.2, d.type_id);
            assert_eq!(row.3, d.locator.as_ref().unwrap().value);
        }
        assert_eq!(records.len(), surfaces.len() - 1);
        assert_eq!(data["missing_definitions"], serde_json::json!(["S99999"]));
    }
}
