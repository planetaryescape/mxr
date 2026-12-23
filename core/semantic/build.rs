use std::path::Path;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=CC");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    if std::env::var_os("CARGO_FEATURE_LOCAL").is_none() {
        return;
    }

    let cc = std::env::var("CC")
        .ok()
        .filter(|value| !value.trim().is_empty());
    let path = cc
        .as_deref()
        .and_then(|compiler| find_clang_rt(compiler, &["--print-file-name=libclang_rt.osx.a"]))
        .or_else(|| find_clang_rt("clang", &["--print-file-name=libclang_rt.osx.a"]))
        .or_else(|| find_clang_rt("xcrun", &["clang", "--print-file-name=libclang_rt.osx.a"]));

    if let Some(lib_path) = path {
        if let Some(dir) = lib_path.parent() {
            println!("cargo:rustc-link-search=native={}", dir.display());
            println!("cargo:rustc-link-lib=clang_rt.osx");
        }
    }
}

fn find_clang_rt(program: &str, args: &[&str]) -> Option<std::path::PathBuf> {
    let output = Command::new(program).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let raw = String::from_utf8_lossy(&output.stdout);
    let candidate = Path::new(raw.trim());
    candidate.is_file().then(|| candidate.to_path_buf())
}
