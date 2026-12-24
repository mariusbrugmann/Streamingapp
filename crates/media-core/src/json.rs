//! Lenient readers: a missing, null or wrongly typed optional field is simply absent.

use serde_json::Value;

pub fn string(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)?
        .as_str()
        .filter(|text| !text.trim().is_empty())
        .map(str::to_owned)
}

pub fn flag(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// `None` when the field is absent or not a list; unusable entries are skipped.
pub fn list<T>(value: &Value, key: &str, read: impl FnMut(&Value) -> Option<T>) -> Option<Vec<T>> {
    Some(
        value
            .get(key)?
            .as_array()?
            .iter()
            .filter_map(read)
            .collect(),
    )
}

pub fn strings(value: &Value, key: &str) -> Option<Vec<String>> {
    list(value, key, |item| item.as_str().map(str::to_owned))
}

/// Text, or a number written as text, which addons often mix up.
pub fn text(value: &Value, key: &str) -> Option<String> {
    match value.get(key)? {
        Value::Number(number) => Some(number.to_string()),
        _ => string(value, key),
    }
}

pub fn number<T: TryFrom<u64>>(value: &Value, key: &str) -> Option<T> {
    value.get(key)?.as_u64()?.try_into().ok()
}
