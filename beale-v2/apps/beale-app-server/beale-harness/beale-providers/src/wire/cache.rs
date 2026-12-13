//! Append tool discovery at its original history position to preserve prefixes.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

/// ChatGPT's subscription backend derives cache affinity from session-id.
/// Research guidance includes the host-assigned agent identity. Hash only this
/// stable prefix, never the growing transcript, loaded tools, or steering.
pub(super) fn codex_affinity(model: &str, input: &[Value]) -> Option<String> {
    let first = input.first().filter(|item| item["role"] == "developer")?;
    let mut digest = Sha256::new();
    digest.update(model.as_bytes());
    digest.update([0]);
    digest.update(first.to_string().as_bytes());
    Some(format!("{:x}", digest.finalize()))
}

pub(super) fn codex_headers(body: &Value) -> reqwest::header::HeaderMap {
    let mut headers = reqwest::header::HeaderMap::new();
    if let Some(key) = body["prompt_cache_key"].as_str()
        && let Ok(value) = reqwest::header::HeaderValue::from_str(key)
    {
        headers.insert("session-id", value);
    }
    headers
}

pub(super) fn prepare(model: &str, input: &[Value], tools: &[Value]) -> (Vec<Value>, Vec<Value>) {
    // Other adapters keep their established tool-registration contract.
    if !model.starts_with("gpt-6") {
        return (input.to_vec(), tools.to_vec());
    }
    let definitions: HashMap<_, _> = tools
        .iter()
        .filter_map(|tool| Some((tool["name"].as_str()?, tool)))
        .collect();
    let mut loaders = HashSet::new();
    let mut loaded = HashSet::new();
    let mut history = Vec::new();
    for item in input {
        history.push(item.clone());
        if item["type"] == "function_call"
            && item["name"] == "load_plugin_or_feature"
            && let Some(id) = item["call_id"].as_str()
        {
            loaders.insert(id);
        }
        if item["type"] != "function_call_output"
            || !item["call_id"]
                .as_str()
                .is_some_and(|id| loaders.contains(id))
        {
            continue;
        }
        let Some(result) = item["output"]
            .as_str()
            .and_then(|output| serde_json::from_str::<Value>(output).ok())
        else {
            continue;
        };
        if result.get("loaded").is_none() {
            continue;
        }
        let Some(names) = result["tools"].as_array() else {
            continue;
        };
        let additions: Vec<_> = names
            .iter()
            .filter_map(Value::as_str)
            .filter_map(|name| {
                let definition = definitions.get(name)?;
                loaded.insert(name.to_owned()).then(|| {
                    let mut tool = (*definition).clone();
                    tool["strict"] = json!(false);
                    tool
                })
            })
            .collect();
        if !additions.is_empty() {
            history.push(json!({"type":"additional_tools","role":"developer","tools":additions}));
        }
    }
    let initial = tools
        .iter()
        .filter(|tool| {
            !tool["name"]
                .as_str()
                .is_some_and(|name| loaded.contains(name))
        })
        .cloned()
        .collect();
    (history, initial)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subscription_affinity_survives_turn_growth_and_partitions_agent_guidance() {
        let mut input = vec![json!({"role":"developer","content":"Example agent A instructions"})];
        let key = codex_affinity("model-example", &input).unwrap();
        assert_eq!(key.len(), 64);
        input.push(json!({"role":"user","content":"A growing example transcript"}));
        input.push(json!({"type":"additional_tools","role":"developer","tools":[]}));
        assert_eq!(
            codex_affinity("model-example", &input).as_deref(),
            Some(key.as_str())
        );
        let body = json!({"prompt_cache_key":key});
        assert_eq!(codex_headers(&body)["session-id"], key);
        input[0]["content"] = json!("Example agent B instructions");
        assert_ne!(codex_affinity("model-example", &input).unwrap(), key);
        assert!(codex_affinity("model-example", &input[1..]).is_none());
        assert!(codex_headers(&json!({})).is_empty());
    }
    #[test]
    fn discovery_preserves_prefix_and_uses_only_registered_definitions() {
        let core = json!({"type":"function","name":"load_plugin_or_feature","parameters":{}});
        let extra = json!({"type":"function","name":"example_lookup","parameters":{}});
        let prefix = vec![
            json!({"role":"developer","content":"Stable example guidance"}),
            json!({"role":"user","content":"Example request"}),
        ];
        let (before, base) = prepare("gpt-6-example", &prefix, std::slice::from_ref(&core));
        let mut next = prefix.clone();
        next.push(json!({"type":"function_call","name":"load_plugin_or_feature","call_id":"load-example"}));
        next.push(json!({"type":"function_call_output","call_id":"load-example","output":json!({"loaded":{"kind":"feature","id":"example"},"tools":["example_lookup","unregistered_example"]}).to_string()}));
        let (after, initial) = prepare("gpt-6-example", &next, &[core.clone(), extra.clone()]);
        assert!(after.starts_with(&before));
        assert_eq!(initial, base);
        assert_eq!(after.last().unwrap()["tools"][0]["name"], extra["name"]);
        assert_eq!(after.last().unwrap()["tools"].as_array().unwrap().len(), 1);
        let later = json!({"type":"function","name":"example_write","parameters":{}});
        let mut second = next.clone();
        second.push(
            json!({"type":"function_call","name":"load_plugin_or_feature","call_id":"load-next"}),
        );
        second.push(json!({"type":"function_call_output","call_id":"load-next","output":json!({"loaded":{"kind":"feature","id":"next-example"},"tools":["example_lookup","example_write"]}).to_string()}));
        let (second, initial) = prepare(
            "gpt-6-example",
            &second,
            &[core.clone(), extra.clone(), later],
        );
        assert!(second.starts_with(&after));
        assert_eq!(initial, base);
        assert_eq!(second.last().unwrap()["tools"].as_array().unwrap().len(), 1);
        let (legacy, legacy_tools) =
            prepare("older-example-model", &next, &[core.clone(), extra.clone()]);
        assert_eq!(legacy, next);
        assert_eq!(legacy_tools, [core.clone(), extra]);
        next[2]["name"] = json!("read");
        let (untrusted, _) = prepare("gpt-6-example", &next, &[core]);
        assert!(
            !untrusted
                .iter()
                .any(|item| item["type"] == "additional_tools")
        );
    }
}
