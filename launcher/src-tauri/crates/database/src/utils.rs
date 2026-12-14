//! Database utility functions

use serde_json::Value;

/// Convert boolean to SQLite integer (0 or 1)
/// Handles undefined (`None`) by passing it through
pub fn bool_to_int(value: Option<bool>) -> Option<i64> {
    value.map(|value| if value { 1 } else { 0 })
}

/// Convert boolean to SQLite integer (0 or 1), with null support
/// Handles undefined and null by passing them through (both are `None` here: a column given
/// either is NULL)
pub fn bool_to_int_or_null(value: Option<bool>) -> Option<i64> {
    value.map(|value| if value { 1 } else { 0 })
}

/// Recursively converts all boolean values in an object to 0/1
/// Useful for preparing data for database insertion
///
/// `{"is_ranked": true, "is_teams": false, "stage": 2}` becomes
/// `{"is_ranked": 1, "is_teams": 0, "stage": 2}`. Objects inside are converted too; lists are
/// left as they are (also the booleans in them), as in the original.
pub fn convert_booleans(obj: &serde_json::Map<String, Value>) -> serde_json::Map<String, Value> {
    let mut result = serde_json::Map::new();
    for (key, value) in obj {
        let converted = match value {
            Value::Bool(value) => Value::Number(if *value { 1 } else { 0 }.into()),
            Value::Object(inner) => Value::Object(convert_booleans(inner)),
            other => other.clone(),
        };
        result.insert(key.clone(), converted);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn booleans_become_zero_and_one() {
        assert_eq!(bool_to_int(None), None);
        assert_eq!(bool_to_int(Some(true)), Some(1));
        assert_eq!(bool_to_int(Some(false)), Some(0));
        assert_eq!(bool_to_int_or_null(None), None);
        assert_eq!(bool_to_int_or_null(Some(true)), Some(1));
        let before = json!({"is_ranked": true, "is_teams": false, "stage": 2, "inner": {"won": true, "n": null}, "list": [true], "name": "x"});
        let after = json!({"is_ranked": 1, "is_teams": 0, "stage": 2, "inner": {"won": 1, "n": null}, "list": [true], "name": "x"});
        assert_eq!(
            serde_json::to_string(&convert_booleans(before.as_object().unwrap())).unwrap(),
            serde_json::to_string(&after).unwrap()
        );
    }
}
