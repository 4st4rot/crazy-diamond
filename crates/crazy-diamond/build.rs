#[path = "build_utils/po.rs"]
mod po;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let translations_dir = manifest_dir.join("translations");

    println!("cargo:rerun-if-changed=translations");
    println!("cargo:rerun-if-changed=build_utils/po.rs");
    if translations_dir.is_dir() {
        let mut catalogs: Vec<PathBuf> = fs::read_dir(&translations_dir)
            .expect("read translations directory")
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("json"))
            .collect();
        catalogs.sort();

        for catalog in catalogs {
            println!("cargo:rerun-if-changed={}", catalog.display());
            let stem = catalog
                .file_stem()
                .and_then(|name| name.to_str())
                .expect("catalog file name");
            if stem == "en" {
                continue;
            }
            let source = fs::read_to_string(&catalog)
                .unwrap_or_else(|e| panic!("read {}: {e}", catalog.display()));
            let entries: BTreeMap<String, serde_json::Value> = serde_json::from_str(&source)
                .unwrap_or_else(|e| panic!("parse {}: {e}", catalog.display()));
            let po = po::render_po(stem, &entries)
                .unwrap_or_else(|e| panic!("render {}: {e}", catalog.display()));
            let target_dir = out_dir
                .join("translations")
                .join(stem)
                .join("LC_MESSAGES");
            fs::create_dir_all(&target_dir).expect("create translation output directory");
            fs::write(target_dir.join("crazy-diamond.po"), po).expect("write PO catalog");
        }
    }

    // Fluent with Prism's dark palette: std inputs (line edits, spin boxes, check boxes) match
    // the custom Prism-styled parts. On Linux the windows go through the Qt backend.
    let config = slint_build::CompilerConfiguration::new()
        .with_style("fluent-dark".into())
        .with_bundled_translations(out_dir.join("translations"))
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/main.slint", config).expect("compile Slint UI");

    // Windows: give the .exe the app icon (Explorer, taskbar, Start menu).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=../../packaging/windows/crazy-diamond.ico");
        winresource::WindowsResource::new()
            .set_icon("../../packaging/windows/crazy-diamond.ico")
            .compile()
            .expect("embed Windows icon");
    }
}
