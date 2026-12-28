//! Structural checks against advertised tool parameters, before review/effects.
//! Tool implementations still own semantic, scope and execution validation.
use serde_json::Value;

pub fn validate(definition: &Value, arguments: &Value) -> Result<(), String> {
    let schema = definition
        .get("parameters")
        .or_else(|| definition.pointer("/function/parameters"))
        .ok_or("Tool parameter schema is unavailable.")?;
    check(schema, arguments, schema, "arguments", 0)
}

fn check(
    schema: &Value,
    value: &Value,
    root: &Value,
    path: &str,
    depth: usize,
) -> Result<(), String> {
    if depth > 32 {
        return Err("Tool arguments or schema are too deeply nested.".into());
    }
    let invalid = || {
        format!(
            "Invalid tool arguments at {path}; use the advertised schema and supply complete values, not a context-elision placeholder."
        )
    };
    if schema == &Value::Bool(false) {
        return Err(invalid());
    }
    if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
        let target = reference
            .strip_prefix('#')
            .and_then(|pointer| root.pointer(pointer))
            .ok_or("Tool schema reference is unavailable.")?;
        check(target, value, root, path, depth + 1)?;
    }
    for key in ["anyOf", "oneOf"] {
        if let Some(options) = schema.get(key).and_then(Value::as_array) {
            let matches = options
                .iter()
                .filter(|option| check(option, value, root, path, depth + 1).is_ok())
                .count();
            if matches == 0 || (key == "oneOf" && matches != 1) {
                return Err(invalid());
            }
        }
    }
    if let Some(all) = schema.get("allOf").and_then(Value::as_array) {
        for part in all {
            check(part, value, root, path, depth + 1)?;
        }
    }
    let matches_type = |kind: &str| match kind {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        "number" => value.is_number(),
        "integer" => {
            value.as_i64().is_some()
                || value.as_u64().is_some()
                || value.as_f64().is_some_and(|n| n.fract() == 0.0)
        }
        _ => false,
    };
    if let Some(kind) = schema.get("type") {
        let valid = kind.as_str().is_some_and(matches_type)
            || kind
                .as_array()
                .is_some_and(|types| types.iter().filter_map(Value::as_str).any(matches_type));
        if !valid {
            return Err(invalid());
        }
    }
    if schema
        .get("enum")
        .and_then(Value::as_array)
        .is_some_and(|choices| !choices.contains(value))
        || schema
            .get("const")
            .is_some_and(|expected| expected != value)
    {
        return Err(invalid());
    }
    if let Some(object) = value.as_object() {
        if let Some(required) = schema.get("required").and_then(Value::as_array) {
            for key in required.iter().filter_map(Value::as_str) {
                if !object.contains_key(key) {
                    return Err(format!(
                        "Missing required tool argument {path}.{key}. Supply the complete action; no review or execution occurred."
                    ));
                }
            }
        }
        for (key, field) in object {
            if let Some(property) = schema
                .get("properties")
                .and_then(|properties| properties.get(key))
            {
                check(property, field, root, &format!("{path}.{key}"), depth + 1)?;
            } else if let Some(additional) = schema.get("additionalProperties") {
                check(additional, field, root, path, depth + 1)?;
            }
        }
    }
    if let Some(items) = value.as_array() {
        if schema
            .get("minItems")
            .and_then(Value::as_u64)
            .is_some_and(|n| (items.len() as u64) < n)
            || schema
                .get("maxItems")
                .and_then(Value::as_u64)
                .is_some_and(|n| (items.len() as u64) > n)
        {
            return Err(invalid());
        }
        if let Some(item_schema) = schema.get("items") {
            for item in items {
                check(item_schema, item, root, path, depth + 1)?;
            }
        }
    }
    if let Some(text) = value.as_str() {
        let length = text.chars().count() as u64;
        if schema
            .get("minLength")
            .and_then(Value::as_u64)
            .is_some_and(|n| length < n)
            || schema
                .get("maxLength")
                .and_then(Value::as_u64)
                .is_some_and(|n| length > n)
        {
            return Err(invalid());
        }
    }
    if let Some(number) = value.as_f64()
        && (schema
            .get("minimum")
            .and_then(Value::as_f64)
            .is_some_and(|n| number < n)
            || schema
                .get("maximum")
                .and_then(Value::as_f64)
                .is_some_and(|n| number > n))
    {
        return Err(invalid());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn placeholders_missing_fields_and_wrong_types_are_correctable_argument_errors() {
        let definition = json!({"parameters":{"type":"object","properties":{"path":{"type":"string"},"content":{"type":"string"},"limit":{"type":"integer","minimum":1,"maximum":16}},"required":["path","content"],"additionalProperties":false}});
        for arguments in [
            json!({"elided":"Earlier content omitted"}),
            json!({"path":"example.txt"}),
            json!({"path":5,"content":"example"}),
            json!({"path":"example.txt","content":"example","limit":17}),
        ] {
            assert!(validate(&definition, &arguments).is_err());
        }
        assert!(
            validate(
                &definition,
                &json!({"path":"example.txt","content":"example","limit":16})
            )
            .is_ok()
        );
    }
    #[test]
    fn nested_arrays_nullable_values_and_local_references_keep_their_contract() {
        let definition = json!({"parameters":{"type":"object","$defs":{"entry":{"type":"object","properties":{"name":{"type":["string","null"]}},"required":["name"]}},"properties":{"items":{"type":"array","items":{"$ref":"#/$defs/entry"},"maxItems":2}},"required":["items"]}});
        assert!(
            validate(
                &definition,
                &json!({"items":[{"name":null},{"name":"example"}]})
            )
            .is_ok()
        );
        assert!(validate(&definition, &json!({"items":[{}]})).is_err());
    }
}
