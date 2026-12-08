use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let manifest_dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR not set"));
    let dist_dir = manifest_dir
        .parent()
        .expect("src-tauri must live under apps/perac-desktop")
        .join("dist");
    if !dist_dir.exists() {
        fs::create_dir_all(&dist_dir).expect("create placeholder frontend dist directory");
    }
    let placeholder_index = dist_dir.join("index.html");
    if !placeholder_index.exists() {
        fs::write(
            &placeholder_index,
            "<!doctype html><html><head><meta charset=\"utf-8\"><title>PerAc</title></head><body></body></html>\n",
        )
        .expect("write placeholder dist/index.html");
    }

    println!("cargo:rerun-if-changed={}", dist_dir.display());
    tauri_build::build();
}
