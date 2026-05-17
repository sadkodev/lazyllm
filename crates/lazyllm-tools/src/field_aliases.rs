use serde_json::Value;

/// Normalize field aliases in a JSON map: for each (alias, canonical) pair,
/// removes `alias` key and inserts `canonical` key with the same value.
pub fn normalize_field_aliases(input: &mut Value, aliases: &[(&str, &str)]) {
    if let Some(map) = input.as_object_mut() {
        for (alias, canonical) in aliases {
            if let Some(v) = map.remove(*alias) {
                map.insert(canonical.to_string(), v);
            }
        }
    }
}
