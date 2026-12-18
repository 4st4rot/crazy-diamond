//! Supported languages: the one list the build script, the runtime and the Settings page share.
//!
//! `build.rs` includes this file directly (`#[path = "src/languages.rs"] mod languages;`), so it
//! must stay free of crate dependencies: the build script compiles it on its own.

/// Supported languages: (code, display name). Empty code = system default.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("", "System default"),
    ("en", "English"),
    ("ru", "Русский"),
];
