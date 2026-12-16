//! Rust i18n runtime: catalog loading, translation, plural rules, and language resolution.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, RwLock};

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

// ---------------------------------------------------------------------------
// Catalog gate (test-only): scans key literals out of the sources and checks
// them against the JSON catalogs.
//
// The scanning and the checks are separate pure helpers so that each can be
// unit-tested with synthetic sources and catalogs.
// ---------------------------------------------------------------------------

#[cfg(test)]
use std::collections::BTreeSet;
#[cfg(test)]
use std::path::{Path, PathBuf};

/// Files directly inside `dir` whose extension is `ext`, sorted for determinism.
#[cfg(test)]
fn files_with_ext(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_file() && path.extension().is_some_and(|e| e == ext))
            .collect(),
        Err(_) => Vec::new(),
    };
    paths.sort();
    paths
}

/// Blank out `//` line comments and `/* ... */` block comments (Rust allows
/// nesting), leaving string literals untouched.
#[cfg(test)]
fn strip_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < src.len() {
        let ch = src[i..].chars().next().unwrap();
        if ch == '"' {
            match parse_string_literal(src, i) {
                Some((_, end)) => {
                    out.push_str(&src[i..end]);
                    i = end;
                }
                None => {
                    out.push_str(&src[i..]);
                    break;
                }
            }
            continue;
        }
        if src[i..].starts_with("//") {
            while i < src.len() {
                let c = src[i..].chars().next().unwrap();
                if c == '\n' {
                    break;
                }
                out.push(' ');
                i += c.len_utf8();
            }
            continue;
        }
        if ch == '\'' {
            // A char literal may contain a quote (`b'"'`); copy it verbatim so it
            // never opens a string literal.
            let len = char_literal_len(src, i);
            out.push_str(&src[i..i + len]);
            i += len;
            continue;
        }
        if src[i..].starts_with("/*") {
            let mut depth = 0usize;
            while i < src.len() {
                if src[i..].starts_with("/*") {
                    depth += 1;
                    out.push_str("  ");
                    i += 2;
                } else if src[i..].starts_with("*/") {
                    depth -= 1;
                    out.push_str("  ");
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    let c = src[i..].chars().next().unwrap();
                    out.push(if c == '\n' { '\n' } else { ' ' });
                    i += c.len_utf8();
                }
            }
            continue;
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Cut a source file at its `#[cfg(test)] mod tests` block, so test helpers and
/// the scanning tests themselves never feed keys back into the scan.
#[cfg(test)]
fn strip_test_modules(src: &str) -> &str {
    let mut offset = 0;
    let mut cfg_test_start: Option<usize> = None;
    for line in src.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed == "#[cfg(test)]" {
            cfg_test_start = Some(offset);
        } else if trimmed.starts_with("mod tests") {
            if let Some(start) = cfg_test_start {
                return &src[..start];
            }
        } else if !trimmed.is_empty() {
            cfg_test_start = None;
        }
        offset += line.len();
    }
    src
}

/// Parse the double-quoted literal that starts at `src.as_bytes()[quote] == b'"'`.
/// Returns the unescaped contents and the index just past the closing quote.
/// Handles the Rust and Slint escape sets plus `\u{...}`.
#[cfg(test)]
fn parse_string_literal(src: &str, quote: usize) -> Option<(String, usize)> {
    let bytes = src.as_bytes();
    if bytes.get(quote) != Some(&b'"') {
        return None;
    }
    let mut out = String::new();
    let mut i = quote + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => return Some((out, i + 1)),
            b'\\' => {
                let escape = *bytes.get(i + 1)?;
                match escape {
                    b'n' => {
                        out.push('\n');
                        i += 2;
                    }
                    b'r' => {
                        out.push('\r');
                        i += 2;
                    }
                    b't' => {
                        out.push('\t');
                        i += 2;
                    }
                    b'0' => {
                        out.push('\0');
                        i += 2;
                    }
                    b'"' | b'\'' | b'\\' | b'{' | b'}' => {
                        out.push(escape as char);
                        i += 2;
                    }
                    b'u' => {
                        let open = i + 2;
                        if bytes.get(open) != Some(&b'{') {
                            out.push('u');
                            i += 2;
                            continue;
                        }
                        let close = src[open..].find('}').map(|rel| open + rel)?;
                        let hex = &src[open + 1..close];
                        if let Some(ch) = u32::from_str_radix(hex, 16).ok().and_then(char::from_u32) {
                            out.push(ch);
                        }
                        i = close + 1;
                    }
                    other => {
                        out.push(other as char);
                        i += 2;
                    }
                }
            }
            _ => {
                let ch = src[i..].chars().next()?;
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    None
}

/// Index of the first non-whitespace byte at or after `i`.
#[cfg(test)]
fn skip_whitespace(bytes: &[u8], mut i: usize) -> usize {
    while let Some(byte) = bytes.get(i) {
        if byte.is_ascii_whitespace() {
            i += 1;
        } else {
            break;
        }
    }
    i
}

/// Byte length of the char literal that starts at `i` (`src[i] == '\''`), or 1
/// for a lifetime apostrophe. Keeps quotes inside `b'"'` from opening a string.
#[cfg(test)]
fn char_literal_len(src: &str, i: usize) -> usize {
    let bytes = src.as_bytes();
    if bytes.get(i) != Some(&b'\'') {
        return 0;
    }
    if bytes.get(i + 1) == Some(&b'\\') {
        // '\n', '\'', '\\', '\u{1F600}'.
        let mut j = i + 2;
        while j < bytes.len() && bytes[j] != b'\'' {
            j += 1;
        }
        if j < bytes.len() {
            j + 1 - i
        } else {
            1
        }
    } else if bytes.get(i + 2) == Some(&b'\'') {
        3
    } else {
        1
    }
}

/// True when a call token at `src[i..]` is a free function, not a method call
/// (`other.t(`) and not the tail of a longer identifier (`translate(`).
#[cfg(test)]
fn at_call_position(src: &str, i: usize) -> bool {
    match src[..i].trim_end().chars().next_back() {
        None => true,
        Some(ch) => !(ch.is_alphanumeric() || ch == '_' || ch == '.'),
    }
}

/// Every `@tr("...")` key in a Slint source, with `true` when the call passes
/// arguments after the string literal.
#[cfg(test)]
fn slint_keys_in_source(raw: &str) -> Vec<(String, bool)> {
    let src = strip_comments(raw);
    let bytes = src.as_bytes();
    let mut keys = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if src[i..].starts_with("@tr(") && at_call_position(&src, i) {
            let arg = skip_whitespace(bytes, i + "@tr(".len());
            if let Some((key, end)) = parse_string_literal(&src, arg) {
                let after = skip_whitespace(bytes, end);
                let positional = bytes.get(after) == Some(&b',');
                keys.push((key, positional));
            }
            i = arg;
            continue;
        }
        let ch = src[i..].chars().next().unwrap();
        if ch == '"' {
            match parse_string_literal(&src, i) {
                Some((_, end)) => {
                    i = end;
                    continue;
                }
                None => break,
            }
        }
        i += ch.len_utf8();
    }
    keys
}

/// Every `@tr("...")` key in the `*.slint` files of `dir`.
#[cfg(test)]
fn scan_slint_keys(dir: &Path) -> Vec<(String, bool)> {
    let mut keys = Vec::new();
    for path in files_with_ext(dir, "slint") {
        if let Ok(raw) = std::fs::read_to_string(&path) {
            keys.extend(slint_keys_in_source(&raw));
        }
    }
    keys.sort();
    keys
}

/// Collect the literal first argument of every `needle("...")` call in `src`.
#[cfg(test)]
fn collect_calls(src: &str, needle: &str, out: &mut Vec<String>) {
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if src[i..].starts_with(needle) && at_call_position(src, i) {
            let arg = skip_whitespace(bytes, i + needle.len());
            if let Some((key, end)) = parse_string_literal(src, arg) {
                out.push(key);
                i = end;
                continue;
            }
        }
        let ch = src[i..].chars().next().unwrap();
        if ch == '"' {
            match parse_string_literal(src, i) {
                Some((_, end)) => {
                    i = end;
                    continue;
                }
                None => break,
            }
        }
        if ch == '\'' {
            i += char_literal_len(src, i);
            continue;
        }
        i += ch.len_utf8();
    }
}

/// Literal keys of `t`/`t_with` calls and of `tn` calls in a Rust source, with
/// comments and the `#[cfg(test)] mod tests` block removed.
#[cfg(test)]
fn rust_keys_in_source(raw: &str) -> (Vec<String>, Vec<String>) {
    let without_comments = strip_comments(raw);
    let src = strip_test_modules(&without_comments);
    let mut plain = Vec::new();
    let mut plural = Vec::new();
    collect_calls(src, "t_with(", &mut plain);
    collect_calls(src, "t(", &mut plain);
    collect_calls(src, "tn(", &mut plural);
    plain.sort();
    plural.sort();
    (plain, plural)
}

/// Literal keys of `t`/`t_with` calls and of `tn` calls found in `dir`'s `*.rs` files.
#[cfg(test)]
fn scan_rust_calls(dir: &Path) -> (Vec<String>, Vec<String>) {
    let mut plain = Vec::new();
    let mut plural = Vec::new();
    for path in files_with_ext(dir, "rs") {
        if let Ok(raw) = std::fs::read_to_string(&path) {
            let (mut file_plain, mut file_plural) = rust_keys_in_source(&raw);
            plain.append(&mut file_plain);
            plural.append(&mut file_plural);
        }
    }
    plain.sort();
    plural.sort();
    (plain, plural)
}

/// All `{ident}` placeholders in `s`; `{}` and `{0}` are skipped (positional).
#[cfg(test)]
fn placeholders(s: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'{' {
            i += 1;
            continue;
        }
        let Some(close) = s[i + 1..].find('}').map(|rel| i + 1 + rel) else {
            break;
        };
        let name = &s[i + 1..close];
        let mut chars = name.chars();
        let valid = match chars.next() {
            Some(first) if first.is_alphabetic() || first == '_' => {
                chars.all(|c| c.is_alphanumeric() || c == '_')
            }
            _ => false,
        };
        if valid {
            found.insert(name.to_string());
        }
        i = close + 1;
    }
    found
}

/// Named placeholders, including `{count}`: `tn` substitutes the number into
/// that slot, so a form that leaves `{count}` out silently drops the count.
#[cfg(test)]
fn named_placeholders(s: &str) -> BTreeSet<String> {
    placeholders(s)
}

/// Positional placeholders of `s`: `{}` is numbered in order, `{N}` keeps `N`.
#[cfg(test)]
fn positional_placeholders(s: &str) -> BTreeSet<usize> {
    let mut found = BTreeSet::new();
    let mut next_implicit = 0usize;
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'{' {
            i += 1;
            continue;
        }
        let Some(close) = s[i + 1..].find('}').map(|rel| i + 1 + rel) else {
            break;
        };
        let inner = &s[i + 1..close];
        if inner.is_empty() {
            found.insert(next_implicit);
            next_implicit += 1;
        } else if inner.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(index) = inner.parse::<usize>() {
                found.insert(index);
                next_implicit = next_implicit.max(index + 1);
            }
        }
        i = close + 1;
    }
    found
}

/// Every string leaf of a catalog entry (a static string, or all plural forms).
#[cfg(test)]
fn translation_strings(value: &Value) -> Vec<&str> {
    match value {
        Value::String(text) => vec![text.as_str()],
        Value::Object(forms) => {
            let mut keys: Vec<&String> = forms.keys().collect();
            keys.sort();
            keys.into_iter()
                .filter_map(|key| forms.get(key).and_then(Value::as_str))
                .collect()
        }
        _ => Vec::new(),
    }
}

/// True when `s` contains a Private Use Area code point (U+E000..=U+F8FF).
#[cfg(test)]
fn contains_pua(s: &str) -> bool {
    s.chars().any(|c| ('\u{E000}'..='\u{F8FF}').contains(&c))
}

/// Problems with one `@tr` key: it must be a non-empty static string in
/// ru.json, and positional placeholders must survive when the call has
/// arguments (Slint allows reordering, so the set matters, not the order).
#[cfg(test)]
fn check_slint_key(key: &str, positional: bool, ru: &HashMap<String, Value>) -> Vec<String> {
    let mut problems = Vec::new();
    if key.is_empty() {
        problems.push("empty @tr key in ui/*.slint".to_string());
    }
    match ru.get(key) {
        Some(Value::String(text)) if !text.is_empty() => {
            if positional && positional_placeholders(key) != positional_placeholders(text) {
                problems.push(format!(
                    "@tr key {key:?}: positional placeholders {:?} do not match ru.json {:?}",
                    positional_placeholders(key),
                    positional_placeholders(text)
                ));
            }
        }
        Some(Value::String(_)) => {
            problems.push(format!("@tr key {key:?} has an empty ru.json value"));
        }
        Some(Value::Object(_)) => {
            problems.push(format!("@tr key {key:?} must be a static string in ru.json"));
        }
        _ => problems.push(format!("@tr key {key:?} is missing from ru.json")),
    }
    problems
}

/// Problems with one `t`/`t_with` key: a non-empty static string in ru.json
/// with the same named placeholders as the key.
#[cfg(test)]
fn check_plain_key(key: &str, ru: &HashMap<String, Value>) -> Vec<String> {
    match ru.get(key) {
        Some(Value::String(text)) if !text.is_empty() => {
            if named_placeholders(key) != named_placeholders(text) {
                vec![format!(
                    "t/t_with key {key:?}: placeholders {:?} do not match ru.json {:?}",
                    named_placeholders(key),
                    named_placeholders(text)
                )]
            } else {
                Vec::new()
            }
        }
        Some(Value::String(_)) => {
            vec![format!("t/t_with key {key:?} has an empty ru.json value")]
        }
        Some(_) => {
            vec![format!("t/t_with key {key:?} must be a static string in ru.json")]
        }
        None => vec![format!("t/t_with key {key:?} is missing from ru.json")],
    }
}

/// Problems with one `tn` key: en.json needs `one`/`other`, ru.json needs
/// `one`/`few`/`many`/`other`, and every form must keep the key's named
/// placeholders.
#[cfg(test)]
fn check_plural_key(
    key: &str,
    en: &HashMap<String, Value>,
    ru: &HashMap<String, Value>,
) -> Vec<String> {
    let mut problems = Vec::new();
    for (lang, catalog, forms) in [
        ("en", en, &["one", "other"][..]),
        ("ru", ru, &["one", "few", "many", "other"][..]),
    ] {
        match catalog.get(key) {
            Some(Value::Object(record)) => {
                for form in forms {
                    match record.get(*form).and_then(Value::as_str) {
                        Some(text) if !text.is_empty() => {
                            if named_placeholders(key) != named_placeholders(text) {
                                problems.push(format!(
                                    "tn key {key:?} form {form:?} ({lang}.json): placeholders {:?} do not match {:?}",
                                    named_placeholders(text),
                                    named_placeholders(key)
                                ));
                            }
                        }
                        _ => problems.push(format!(
                            "tn key {key:?} is missing the {form:?} form in {lang}.json"
                        )),
                    }
                }
            }
            Some(_) => problems.push(format!(
                "tn key {key:?} must be a plural object in {lang}.json"
            )),
            None => problems.push(format!("tn key {key:?} is missing from {lang}.json")),
        }
    }
    problems
}

/// Every `LANGUAGES` code except the empty system default must resolve to a
/// non-empty catalog.
#[cfg(test)]
fn missing_catalog_problems(catalogs: &[(&str, &HashMap<String, Value>)]) -> Vec<String> {
    let mut problems = Vec::new();
    for (code, name) in LANGUAGES {
        if code.is_empty() {
            continue;
        }
        match catalogs.iter().find(|(candidate, _)| candidate == code) {
            Some((_, entries)) if !entries.is_empty() => {}
            Some(_) => problems.push(format!(
                "LANGUAGES code '{code}' ({name}) resolves to an empty catalog"
            )),
            None => problems.push(format!("LANGUAGES code '{code}' ({name}) has no catalog")),
        }
    }
    problems
}

/// Private-use glyphs in any key or value of a catalog.
#[cfg(test)]
fn pua_problems(catalog: &HashMap<String, Value>, lang: &str) -> Vec<String> {
    let mut problems = Vec::new();
    for (key, value) in catalog {
        if contains_pua(key) {
            problems.push(format!("PUA glyph in the {lang}.json key {key:?}"));
        }
        for text in translation_strings(value) {
            if contains_pua(text) {
                problems.push(format!("PUA glyph in the {lang}.json value of key {key:?}"));
            }
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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

    #[test]
    fn slint_and_rust_keys_exist_with_valid_shapes_and_placeholders() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let ui_dir = root.join("ui");
        let src_dir = root.join("src");
        let en = en_catalog();
        let ru = ru_catalog();

        // The gate must fail loudly rather than pass because it scanned nothing.
        assert!(!en.is_empty(), "en.json catalog is empty");
        assert!(!ru.is_empty(), "ru.json catalog is empty");
        assert!(
            !files_with_ext(&ui_dir, "slint").is_empty(),
            "no *.slint files found in {}",
            ui_dir.display()
        );
        assert!(
            !files_with_ext(&src_dir, "rs").is_empty(),
            "no *.rs files found in {}",
            src_dir.display()
        );

        let mut problems = Vec::new();
        problems.extend(missing_catalog_problems(&[("en", en), ("ru", ru)]));
        for (lang, catalog) in [("en", en), ("ru", ru)] {
            problems.extend(pua_problems(catalog, lang));
        }
        for (key, positional) in scan_slint_keys(&ui_dir) {
            problems.extend(check_slint_key(&key, positional, ru));
        }
        let (plain_keys, plural_keys) = scan_rust_calls(&src_dir);
        // Rust call sites exist from the settings page on: an empty scan means the scanner broke.
        assert!(
            !plain_keys.is_empty(),
            "no t(...) keys found in {}",
            src_dir.display()
        );
        for key in &plain_keys {
            problems.extend(check_plain_key(key, ru));
        }
        for key in &plural_keys {
            problems.extend(check_plural_key(key, en, ru));
        }
        for (code, name) in LANGUAGES {
            if code.is_empty() {
                continue;
            }
            let path = root.join("translations").join(format!("{code}.json"));
            if !path.is_file() {
                problems.push(format!(
                    "LANGUAGES code '{code}' ({name}) has no catalog at {}",
                    path.display()
                ));
            }
        }
        assert!(problems.is_empty(), "i18n catalog problems:\n{}", problems.join("\n"));
    }

    // ----- helper unit tests -------------------------------------------------
    // These prove the gate above is not vacuous: each check catches the class of
    // damage it exists for.

    fn catalog(value: serde_json::Value) -> HashMap<String, Value> {
        serde_json::from_value(value).expect("catalog fixture")
    }

    #[test]
    fn scanner_reads_slint_keys_and_ignores_comments_and_strings() {
        let src = r#"
            // @tr("line comment")
            /* @tr("block comment") */
            Text { text: @tr("Hello"); }
            Text { text: @tr("Hi {}", name); }
            Text { text: @tr("Line\nbreak"); }
            property <string> s: "literal with @tr(\"inside\")";
        "#;
        assert_eq!(
            slint_keys_in_source(src),
            vec![
                ("Hello".to_string(), false),
                ("Hi {}".to_string(), true),
                ("Line\nbreak".to_string(), false),
            ]
        );
    }

    #[test]
    fn scanner_reads_rust_keys_and_ignores_comments_strings_and_test_modules() {
        let src = r#"
            pub fn t(key: &str) -> String { key.to_string() }
            // t("line comment")
            /* t("block comment") */
            fn wire() {
                let a = t("Hello");
                let b = t_with("Hello {name}", &[("name", "x".into())]);
                let c = tn("{count} files", 2, &[]);
                let d = other.t("method call");
                let e = "t(\"inside a string\")";
            }
            #[cfg(test)]
            mod tests {
                #[test]
                fn helper() { let _ = t("test only"); }
            }
        "#;
        let (plain, plural) = rust_keys_in_source(src);
        assert_eq!(plain, vec!["Hello".to_string(), "Hello {name}".to_string()]);
        assert_eq!(plural, vec!["{count} files".to_string()]);
    }

    #[test]
    fn validator_flags_missing_ru_keys() {
        let ru = catalog(json!({ "Hello": "Привет" }));
        assert!(check_plain_key("Hello", &ru).is_empty());
        assert!(
            check_plain_key("Missing", &ru)
                .iter()
                .any(|p| p.contains("missing from ru.json"))
        );
        assert!(
            check_slint_key("Missing too", false, &ru)
                .iter()
                .any(|p| p.contains("missing from ru.json"))
        );
    }

    #[test]
    fn validator_flags_placeholder_mismatches() {
        let ru = catalog(json!({
            "Hello {name}": "Привет {other}",
            "{} of {}": "{} из {}",
            "Hi {}": "Привет {}, {}",
        }));
        assert!(
            check_plain_key("Hello {name}", &ru)
                .iter()
                .any(|p| p.contains("placeholders"))
        );
        assert!(
            check_slint_key("Hi {}", true, &ru)
                .iter()
                .any(|p| p.contains("placeholders"))
        );
        // Reordered positional arguments are fine.
        assert!(check_slint_key("{} of {}", true, &ru).is_empty());
        // Without arguments the @tr call never substitutes placeholders.
        assert!(check_slint_key("Hi {}", false, &ru).is_empty());
    }

    #[test]
    fn validator_flags_missing_plural_forms() {
        let en = catalog(json!({
            "{count} files": { "one": "{count} file", "other": "{count} files" }
        }));
        let ru = catalog(json!({
            "{count} files": { "one": "{count} файл", "other": "{count} файла" }
        }));
        let problems = check_plural_key("{count} files", &en, &ru);
        assert!(
            problems.iter().any(|p| p.contains("few") && p.contains("ru.json")),
            "{problems:?}"
        );
        assert!(
            problems.iter().any(|p| p.contains("many") && p.contains("ru.json")),
            "{problems:?}"
        );
        assert!(!problems.iter().any(|p| p.contains("en.json")), "{problems:?}");
    }

    #[test]
    fn validator_flags_placeholders_dropped_from_a_plural_form() {
        let en = catalog(json!({
            "{count} files of {total}": {
                "one": "{count} file of {total}",
                "other": "{count} files of {total}"
            }
        }));
        let ru = catalog(json!({
            "{count} files of {total}": {
                "one": "{count} файл",
                "few": "{count} файла из {total}",
                "many": "{count} файлов из {total}",
                "other": "{count} файла из {total}"
            }
        }));
        let problems = check_plural_key("{count} files of {total}", &en, &ru);
        assert!(
            problems
                .iter()
                .any(|p| p.contains("one") && p.contains("ru.json") && p.contains("placeholders")),
            "{problems:?}"
        );

        // `tn` substitutes `{count}` into that slot, so dropping it must fail.
        let ru = catalog(json!({
            "{count} files of {total}": {
                "one": "файл из {total}",
                "few": "{count} файла из {total}",
                "many": "{count} файлов из {total}",
                "other": "{count} файла из {total}"
            }
        }));
        let problems = check_plural_key("{count} files of {total}", &en, &ru);
        assert!(
            problems
                .iter()
                .any(|p| p.contains("one") && p.contains("ru.json") && p.contains("placeholders")),
            "{problems:?}"
        );
        assert_eq!(problems.len(), 1, "{problems:?}");

        // Every form carrying both placeholders is clean.
        let ru = catalog(json!({
            "{count} files of {total}": {
                "one": "{count} файл из {total}",
                "few": "{count} файла из {total}",
                "many": "{count} файлов из {total}",
                "other": "{count} файла из {total}"
            }
        }));
        let problems = check_plural_key("{count} files of {total}", &en, &ru);
        assert!(problems.is_empty(), "{problems:?}");
    }

    #[test]
    fn validator_flags_private_use_glyphs() {
        let ru = catalog(json!({
            "Icon": "x\u{E000}",
            "Plain": "ok",
            "Bad key \u{E001}": "ok"
        }));
        let problems = pua_problems(&ru, "ru");
        assert_eq!(problems.len(), 2, "{problems:?}");
    }

    #[test]
    fn validator_flags_missing_catalogs() {
        let ru = catalog(json!({ "Hello": "Привет" }));
        let problems = missing_catalog_problems(&[("ru", &ru)]);
        assert!(problems.iter().any(|p| p.contains("'en'")), "{problems:?}");
        assert!(!problems.iter().any(|p| p.contains("'ru'")), "{problems:?}");

        let empty: HashMap<String, Value> = HashMap::new();
        let problems = missing_catalog_problems(&[("en", &empty), ("ru", &ru)]);
        assert!(
            problems.iter().any(|p| p.contains("'en'") && p.contains("empty")),
            "{problems:?}"
        );
    }
}
