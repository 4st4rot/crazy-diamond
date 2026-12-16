//! Rust i18n runtime: catalog loading, translation, plural rules, and language resolution.

use std::collections::HashMap;
use std::sync::{RwLock, OnceLock, Mutex};

use serde_json::Value;

/// Supported languages: (code, display name). Empty code = system default.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("", "System default"),
    ("en", "English"),
    ("ru", "Русский"),
];

// Internal catalog storage.
static EN_CATALOG: OnceLock<HashMap<String, Value>> = OnceLock::new();
static RU_CATALOG: OnceLock<HashMap<String, Value>> = OnceLock::new();

// Global current language (ISO code: "en" or "ru").
static CURRENT_LANG: RwLock<&'static str> = RwLock::new("en");

// Mutex for serializing language-switch tests.
static TEST_LOCK: Mutex<()> = Mutex::new(());

/// Get a reference to the English catalog (plural records only).
fn en_catalog() -> &'static HashMap<String, Value> {
    EN_CATALOG.get_or_init(|| {
        let source = include_str!("../translations/en.json");
        serde_json::from_str(source).expect("parse en.json")
    })
}

/// Get a reference to the Russian catalog (strings + plural records).
fn ru_catalog() -> &'static HashMap<String, Value> {
    RU_CATALOG.get_or_init(|| {
        let source = include_str!("../translations/ru.json");
        serde_json::from_str(source).expect("parse ru.json")
    })
}

/// Get catalog for a language code.
fn catalog_for(lang: &str) -> &'static HashMap<String, Value> {
    match lang {
        "en" => en_catalog(),
        "ru" => ru_catalog(),
        _ => en_catalog(),
    }
}

/// Resolve a locale string to a supported language code.
pub fn resolve_locale(locale: &str) -> &'static str {
    let base = locale
        .split(['_', '-', '@'])
        .next()
        .unwrap_or(locale)
        .to_lowercase();
    
    // Check if the base language is supported
    for (code, _) in LANGUAGES {
        if *code == base && !code.is_empty() {
            return code;
        }
    }
    "en"
}

/// Resolve a language setting to a supported language code.
pub fn resolve(setting: &str) -> &'static str {
    let setting = setting.trim();
    if setting.is_empty() {
        // System default
        if let Some(sys_locale) = sys_locale::get_locale() {
            resolve_locale(&sys_locale)
        } else {
            "en"
        }
    } else {
        resolve_locale(setting)
    }
}

/// Get the current process language.
pub fn current() -> &'static str {
    &*CURRENT_LANG.read().unwrap()
}

/// Apply a language setting: resolve it, update process language, and select Slint bundled translation.
/// Logs (does not panic) if the Slint call is unavailable or fails.
pub fn apply(setting: &str) -> &'static str {
    let lang = resolve(setting);
    
    // Update global current language
    {
        let mut guard = CURRENT_LANG.write().unwrap();
        *guard = lang;
    }
    
    // Select Slint bundled translation
    if let Err(e) = slint::select_bundled_translation(lang) {
        tracing::warn!("Failed to select Slint bundled translation for '{}': {}", lang, e);
    }
    
    lang
}

/// Get a translated string for a key in a specific language.
/// Falls back to English key with placeholders substituted if translation missing.
fn translate(lang: &str, key: &str, args: &[(&str, String)], count: Option<i64>) -> String {
    let catalog = catalog_for(lang);
    
    // Try to find translation in the catalog
    if let Some(value) = catalog.get(key) {
        let translation = match value {
            Value::String(s) => s.as_str(),
            Value::Object(obj) => {
                // Plural form - select appropriate form
                if let Some(n) = count {
                    let category = plural_category(lang, n);
                    if let Some(form) = obj.get(category).and_then(|v| v.as_str()) {
                        form
                    } else if let Some(form) = obj.get("other").and_then(|v| v.as_str()) {
                        form
                    } else if let Some(form) = obj.get("many").and_then(|v| v.as_str()) {
                        form
                    } else {
                        key // fallback to key
                    }
                } else {
                    // No count provided for plural key, use "other" or first available
                    if let Some(form) = obj.get("other").and_then(|v| v.as_str()) {
                        form
                    } else if let Some(form) = obj.values().next().and_then(|v| v.as_str()) {
                        form
                    } else {
                        key
                    }
                }
            }
            _ => key,
        };
        
        // Substitute placeholders
        return substitute_placeholders(translation, args, count);
    }
    
    // Missing translation: warn and fall back to English key with placeholders
    tracing::warn!("Missing translation for key '{}' in language '{}'", key, lang);
    substitute_placeholders(key, args, count)
}

/// Substitute {name} placeholders and {count} if provided.
fn substitute_placeholders(template: &str, args: &[(&str, String)], count: Option<i64>) -> String {
    let mut result = template.to_string();
    
    // Substitute named placeholders {name}
    for (name, value) in args {
        let placeholder = format!("{{{}}}", name);
        result = result.replace(&placeholder, value);
    }
    
    // Substitute {count} if provided
    if let Some(n) = count {
        result = result.replace("{count}", &n.to_string());
    }
    
    result
}

/// Determine plural category for a language and count.
/// Russian: one (1, 21, 31...), few (2-4, 22-24...), many (0, 5-20, 25-30...), other (fractions)
/// English: one (1), other (everything else)
pub fn plural_category(lang: &str, n: i64) -> &'static str {
    match lang {
        "ru" => {
            let n_abs = n.abs();
            let n_mod10 = n_abs % 10;
            let n_mod100 = n_abs % 100;
            
            if n_mod10 == 1 && n_mod100 != 11 {
                "one"
            } else if n_mod10 >= 2 && n_mod10 <= 4 && (n_mod100 < 10 || n_mod100 >= 20) {
                "few"
            } else {
                "many"
            }
        }
        "en" => {
            if n == 1 {
                "one"
            } else {
                "other"
            }
        }
        _ => "other",
    }
}

/// Lock for serializing language-switch tests.
#[cfg(test)]
pub(crate) fn test_lock() -> std::sync::MutexGuard<'static, ()> {
    TEST_LOCK.lock().unwrap()
}

/// Translate a key using the current language.
pub fn t(key: &str) -> String {
    translate(current(), key, &[], None)
}

/// Translate a key with named placeholder arguments.
pub fn t_with(key: &str, args: &[(&str, String)]) -> String {
    translate(current(), key, args, None)
}

/// Translate a plural key with count and optional named placeholders.
pub fn tn(key: &str, count: i64, args: &[(&str, String)]) -> String {
    let mut all_args = args.to_vec();
    all_args.push(("count", count.to_string()));
    translate(current(), key, &all_args, Some(count))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_regions_and_unknown_locales() {
        assert_eq!(resolve_locale("ru_RU.UTF-8"), "ru");
        assert_eq!(resolve_locale("ru-RU"), "ru");
        assert_eq!(resolve_locale("ru@euro"), "ru");
        assert_eq!(resolve_locale("en_US"), "en");
        assert_eq!(resolve_locale("de_DE"), "en");
        assert_eq!(resolve_locale("C"), "en");
        assert_eq!(resolve("ru"), "ru");
        assert_eq!(resolve("en"), "en");
        assert_eq!(resolve("de"), "en");
    }

    #[test]
    fn translates_and_falls_back_with_placeholders() {
        let _lock = test_lock();
        apply("ru");
        assert_eq!(translate("ru", "All downloads", &[], None), "Все скачивания");
        assert_eq!(
            translate("ru", "missing {name}", &[("name", "x".into())], None),
            "missing x"
        );
        apply("en");
        assert_eq!(translate("en", "All downloads", &[], None), "All downloads");
    }

    #[test]
    fn russian_and_english_plural_rules() {
        for (n, form) in [
            (1, "one"),
            (2, "few"),
            (5, "many"),
            (11, "many"),
            (21, "one"),
            (101, "one"),
            (111, "many"),
        ] {
            assert_eq!(plural_category("ru", n), form);
        }
        assert_eq!(plural_category("en", 1), "one");
        assert_eq!(plural_category("en", 2), "other");
    }

    #[test]
    fn catalogs_exist_for_all_languages() {
        for (code, _) in LANGUAGES {
            if !code.is_empty() {
                assert!(catalog_for(code).len() > 0);
            }
        }
    }

    #[test]
    fn en_is_subset_of_ru() {
        for key in en_catalog().keys() {
            assert!(ru_catalog().contains_key(key), "en key missing from ru: {key}");
        }
    }

    #[test]
    fn no_pua_in_catalogs() {
        fn check_value(v: &Value) -> bool {
            match v {
                Value::String(s) => s.chars().any(|c| (c as u32) >= 0xE000 && (c as u32) <= 0xF8FF),
                Value::Object(obj) => obj.values().any(check_value),
                _ => false,
            }
        }
        for (key, val) in en_catalog() {
            assert!(!check_value(val), "PUA in en.json value for key: {key}");
        }
        for (key, val) in ru_catalog() {
            assert!(!check_value(val), "PUA in ru.json value for key: {key}");
        }
    }

    #[test]
    fn ru_plural_forms_complete() {
        for (key, val) in ru_catalog() {
            if let Value::Object(plurals) = val {
                for form in ["one", "few", "many", "other"] {
                    assert!(plurals.get(form).is_some(), "ru key {key} missing form {form}");
                }
            }
        }
    }

    #[test]
    fn en_plural_forms_complete() {
        for (key, val) in en_catalog() {
            if let Value::Object(plurals) = val {
                assert!(plurals.get("one").is_some(), "en key {key} missing form 'one'");
                assert!(plurals.get("other").is_some(), "en key {key} missing form 'other'");
            }
        }
    }
}
