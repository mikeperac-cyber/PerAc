use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

fn main() {
    let manifest_dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR not set"));
    let starter_root = manifest_dir.join("../../templates/starter");
    if !starter_root.is_dir() {
        panic!(
            "starter template directory missing: {}",
            starter_root.display()
        );
    }

    println!("cargo:rerun-if-changed={}", starter_root.display());

    let mut files = Vec::new();
    collect_files(&starter_root, &starter_root, &mut files);
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR not set"));
    let dest_path = out_dir.join("starter_manifest.rs");
    let mut out = fs::File::create(&dest_path).expect("create starter_manifest.rs");

    writeln!(out, "pub const STARTER_FILES: &[(&str, &[u8])] = &[").unwrap();
    for (rel, abs) in files {
        let abs_str = abs.to_string_lossy();
        writeln!(out, "    ({rel:?}, include_bytes!({abs_str:?})),").unwrap();
    }
    writeln!(out, "];").unwrap();
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", dir.display()))
        .collect::<Result<Vec<_>, _>>()
        .unwrap_or_else(|e| panic!("failed to read entry in {}: {e}", dir.display()));
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let file_name = entry.file_name();
        if file_name.to_string_lossy().starts_with(".perac-") {
            continue;
        }
        let path = entry.path();
        println!("cargo:rerun-if-changed={}", path.display());
        if path.is_dir() {
            collect_files(root, &path, out);
        } else if path.is_file() {
            let rel = path
                .strip_prefix(root)
                .expect("starter file under root")
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, path));
        }
    }
}
