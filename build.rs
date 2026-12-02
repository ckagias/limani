//! Builds Limani's icon into the exe, so File Explorer, the dock and its windows show it.

fn main() {
    println!("cargo:rerun-if-changed=limani.rc");
    println!("cargo:rerun-if-changed=assets/limani.ico");
    embed_resource::compile("limani.rc", embed_resource::NONE)
        .manifest_optional()
        .unwrap();
}
