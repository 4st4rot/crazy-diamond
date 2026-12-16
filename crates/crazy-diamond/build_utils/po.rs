use std::collections::BTreeMap;

use serde_json::Value;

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

pub fn render_po(
    language: &str,
    entries: &BTreeMap<String, Value>,
) -> Result<String, String> {
    let mut out = String::new();
    out.push_str("msgid \"\"\n");
    out.push_str("msgstr \"\"\n");
    out.push_str("\"Content-Type: text/plain; charset=UTF-8\\n\"\n");
    out.push_str(&format!("\"Language: {}\\n\"\n", escape_po(language)));
    out.push_str(&format!("\"Plural-Forms: {}\\n\"\n", escape_po(plural_forms(language))));
    out.push('\n');

    for (key, value) in entries {
        if key.is_empty() {
            return Err("translation key must not be empty".to_string());
        }
        match value {
            Value::String(text) => {
                out.push_str(&format!("msgid \"{}\"\n", escape_po(key)));
                out.push_str(&format!("msgstr \"{}\"\n\n", escape_po(text)));
            }
            // Plural objects are handled by Slint @tr plural lookups, not plain PO entries.
            Value::Object(_) => continue,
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
