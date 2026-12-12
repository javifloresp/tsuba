use std::env;
use std::path::PathBuf;

fn main() {
    let os = match env::var("CARGO_CFG_TARGET_OS").unwrap().as_str() {
        "macos" => "mac",
        "linux" => "linux",
        other => panic!("libghostty-vt no está compilada para {other}"),
    };
    let lib = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap())
        .join("../../vendor/vt")
        .join(os)
        .join("lib");
    assert!(
        lib.join("libghostty-vt.a").exists(),
        "falta {}: corre scripts/vt.sh {os}",
        lib.display()
    );
    println!("cargo:rustc-link-search=native={}", lib.display());
    println!("cargo:rustc-link-lib=static=ghostty-vt");
    println!(
        "cargo:rerun-if-changed={}",
        lib.join("libghostty-vt.a").display()
    );
}
