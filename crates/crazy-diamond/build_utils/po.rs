use std::collections::BTreeMap;

use serde_json::Value;

/// The plural categories a catalog may carry. A form outside this set is a typo, not a rule.
const PLURAL_FORMS: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];

pub fn escape_po(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out
}

/// The plural rule gettext needs for a language, so Slint never falls back to its `n != 1` default.
fn plural_forms(language: &str) -> &'static str {
    match language {
        "ru" => "nplurals=3; plural=(n%10==1 && n%100!=11 ? 0 : n%10>=2 && n%10<=4 && (n%100<12 || n%100>14) ? 1 : 2);",
        _ => "nplurals=2; plural=(n != 1);",
    }
}

/// Validate one parsed catalog: every key is non-empty, every value is a non-empty string or a
/// plural object of non-empty strings, and the source-language catalog (`en`) holds plural
/// objects only. The catalog gate in `i18n.rs` adds the required forms, the placeholders and the
/// cross-catalog checks.
pub fn validate_catalog(language: &str, entries: &BTreeMap<String, Value>) -> Result<(), String> {
    for (key, value) in entries {
        if key.is_empty() {
            return Err("translation key must not be empty".to_string());
        }
        match value {
            Value::String(text) => {
                if language == "en" {
                    return Err(format!(
                        "{key:?} is a static string in en.json, which holds plural records only"
                    ));
                }
                if text.is_empty() {
                    return Err(format!("translation for {key:?} is an empty string"));
                }
            }
            Value::Object(forms) => {
                if forms.is_empty() {
                    return Err(format!("translation for {key:?} is an empty plural object"));
                }
                for (form, value) in forms {
                    if !PLURAL_FORMS.contains(&form.as_str()) {
                        return Err(format!(
                            "translation for {key:?} has an unknown plural form {form:?}"
                        ));
                    }
                    match value {
                        Value::String(text) if !text.is_empty() => {}
                        Value::String(_) => {
                            return Err(format!("translation for {key:?} form {form:?} is empty"));
                        }
                        other => {
                            return Err(format!(
                                "translation for {key:?} form {form:?} must be a string, got {other}"
                            ));
                        }
                    }
                }
                if language == "en" {
                    for form in ["one", "other"] {
                        if !forms.contains_key(form) {
                            return Err(format!(
                                "translation for {key:?} is missing the {form:?} form in en.json"
                            ));
                        }
                    }
                }
            }
            other => {
                return Err(format!(
                    "translation for {key:?} must be a string or plural object, got {other}"
                ));
            }
        }
    }
    Ok(())
}

pub fn render_po(
    language: &str,
    entries: &BTreeMap<String, Value>,
) -> Result<String, String> {
    validate_catalog(language, entries)?;
    let mut out = String::new();
    out.push_str("msgid \"\"\n");
    out.push_str("msgstr \"\"\n");
    out.push_str("\"Content-Type: text/plain; charset=UTF-8\\n\"\n");
    out.push_str(&format!("\"Language: {}\\n\"\n", escape_po(language)));
    out.push_str(&format!("\"Plural-Forms: {}\\n\"\n", escape_po(plural_forms(language))));
    out.push('\n');

    for (key, value) in entries {
        match value {
            Value::String(text) => {
                out.push_str(&format!("msgid \"{}\"\n", escape_po(key)));
                out.push_str(&format!("msgstr \"{}\"\n\n", escape_po(text)));
            }
            // Plural objects are handled by Slint @tr plural lookups, not plain PO entries.
            Value::Object(_) => continue,
            // `validate_catalog` has already rejected everything else.
            other => {
                return Err(format!(
                    "translation for {key:?} must be a string or plural object, got {other}"
                ));
            }
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn renders_sorted_po_and_escapes_strings() {
        let mut entries = BTreeMap::new();
        entries.insert(
            "b".to_string(),
            json!("quote \" backslash \\ newline\nend"),
        );
        entries.insert("a".to_string(), json!("Альфа"));

        let output = render_po("ru", &entries).expect("render PO");
        let a_pos = output.find("msgid \"a\"").expect("msgid a");
        let b_pos = output.find("msgid \"b\"").expect("msgid b");
        assert!(a_pos < b_pos, "entries must be sorted by msgid");
        assert!(output.contains("msgstr \"quote \\\" backslash \\\\ newline\\nend\""));
        assert!(output.contains("\"Content-Type: text/plain; charset=UTF-8\\n\""));
        assert!(output.contains("Language: ru"));
    }

    #[test]
    fn skips_plural_objects_and_rejects_non_text_values() {
        let mut entries = BTreeMap::new();
        entries.insert(
            "items".to_string(),
            json!({"one": "{count} item", "other": "{count} items"}),
        );
        entries.insert("greeting".to_string(), json!("Привет"));

        let output = render_po("ru", &entries).expect("render PO");
        assert!(!output.contains("msgid \"items\""));
        assert!(output.contains("msgid \"greeting\""));

        let mut numbers = BTreeMap::new();
        numbers.insert("bad".to_string(), json!(42));
        assert!(render_po("ru", &numbers).is_err());

        let mut nulls = BTreeMap::new();
        nulls.insert("bad".to_string(), Value::Null);
        assert!(render_po("ru", &nulls).is_err());
    }

    /// A catalog entry is either a non-empty string or a plural object of non-empty strings.
    /// Empty values, malformed forms and the source language's static strings are build errors.
    #[test]
    fn validate_catalog_rejects_empty_and_malformed_entries() {
        let mut empty_string = BTreeMap::new();
        empty_string.insert("key".to_string(), json!(""));
        assert!(validate_catalog("ru", &empty_string).is_err());

        let mut empty_object = BTreeMap::new();
        empty_object.insert("key".to_string(), json!({}));
        assert!(validate_catalog("ru", &empty_object).is_err());

        let mut unknown_form = BTreeMap::new();
        unknown_form.insert("key".to_string(), json!({"one": "a", "lots": "b"}));
        assert!(validate_catalog("ru", &unknown_form).is_err());

        let mut empty_form = BTreeMap::new();
        empty_form.insert("key".to_string(), json!({"one": "", "other": "b"}));
        assert!(validate_catalog("ru", &empty_form).is_err());

        let mut non_string_leaf = BTreeMap::new();
        non_string_leaf.insert("key".to_string(), json!({"one": 1, "other": "b"}));
        assert!(validate_catalog("ru", &non_string_leaf).is_err());

        // `en.json` is the plural records of the source language: a static string is a mistake.
        let mut english_static = BTreeMap::new();
        english_static.insert("Hello".to_string(), json!("Hello"));
        assert!(validate_catalog("en", &english_static).is_err());
        let mut english_plural = BTreeMap::new();
        english_plural.insert("items".to_string(), json!({"one": "item", "other": "items"}));
        assert!(validate_catalog("en", &english_plural).is_ok());
        let mut english_missing_one = BTreeMap::new();
        english_missing_one.insert("items".to_string(), json!({"other": "items"}));
        assert!(validate_catalog("en", &english_missing_one).is_err());
        let mut english_empty_one = BTreeMap::new();
        english_empty_one.insert("items".to_string(), json!({"one": "", "other": "items"}));
        assert!(validate_catalog("en", &english_empty_one).is_err());

        // A static string is fine in every other language.
        let mut russian = BTreeMap::new();
        russian.insert("Hello".to_string(), json!("Привет"));
        assert!(validate_catalog("ru", &russian).is_ok());
    }

    #[test]
    fn header_declares_the_plural_rule_of_the_language() {
        let entries = BTreeMap::new();
        let ru = render_po("ru", &entries).expect("render PO");
        assert!(
            ru.contains("\"Plural-Forms: nplurals=3; plural=(n%10==1 && n%100!=11 ? 0 : n%10>=2 && n%10<=4 && (n%100<12 || n%100>14) ? 1 : 2);\\n\""),
            "{ru}"
        );
        let en = render_po("en", &entries).expect("render PO");
        assert!(
            en.contains("\"Plural-Forms: nplurals=2; plural=(n != 1);\\n\""),
            "{en}"
        );
        let other = render_po("de", &entries).expect("render PO");
        assert!(other.contains("nplurals=2; plural=(n != 1);"), "{other}");
    }
}
