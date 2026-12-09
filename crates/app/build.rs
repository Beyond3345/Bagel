//! Embeds `assets/icons/**/*.svg` as a static table, so the binary carries its icons.

use std::fmt::Write as _;
use std::path::Path;

fn main() {
    // GPUI's Windows backend loads icon resource 1 as the window icon
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=app.rc");
        println!("cargo:rerun-if-changed=../../assets/logo/bagel.ico");
        embed_resource::compile("app.rc", embed_resource::NONE)
            .manifest_optional()
            .unwrap_or_else(|e| panic!("can't put the icon into bagel.exe: {e}"));
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut table = String::from("pub static ICONS: &[(&str, &[u8])] = &[\n");
    for set in ["course", "ui"] {
        let dir = root.join("icons").join(set);
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut files: Vec<_> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
        files.sort();
        for path in files
            .into_iter()
            .filter(|p| p.extension().is_some_and(|x| x == "svg"))
        {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let _ = writeln!(
                table,
                "    (\"icons/{set}/{name}\", include_bytes!({:?})),",
                path.display().to_string()
            );
        }
    }
    table.push_str("];\n");
    let out = Path::new(&std::env::var("OUT_DIR").unwrap_or_default()).join("icons.rs");
    if let Err(e) = std::fs::write(&out, table) {
        println!("cargo:warning=can't write {}: {e}", out.display());
    }
}
