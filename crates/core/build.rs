// Compiles the updater's public key in when assets/update-key.pub exists (cargo xtask update-key new).
fn main() {
    let key = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/update-key.pub");
    println!("cargo:rerun-if-changed={}", key.display());
    if let Ok(k) = std::fs::read_to_string(&key) {
        println!("cargo:rustc-env=BAGEL_UPDATE_PUB={}", k.trim());
    }
}
