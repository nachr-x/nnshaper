use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    match target_os.as_str() {
        "macos" => build_macos(),
        "windows" => build_windows(),
        _ => {}
    }
}

fn build_macos() {
    println!("cargo:rerun-if-changed=src/darwin_net.c");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    let obj_path = out_dir.join("darwin_net.o");
    let lib_path = out_dir.join("libdarwin_net.a");

    let clang_status = Command::new("clang")
        .args([
            "-c",
            "-O2",
            "-Wall",
            "-Wextra",
            "-fPIC",
            "-fblocks",
            "src/darwin_net.c",
            "-o",
        ])
        .arg(&obj_path)
        .status()
        .expect("failed to invoke clang");
    assert!(clang_status.success(), "clang failed to compile src/darwin_net.c");

    let ar_status = Command::new("ar")
        .arg("rcs")
        .arg(&lib_path)
        .arg(&obj_path)
        .status()
        .expect("failed to invoke ar");
    assert!(ar_status.success(), "ar failed to create libdarwin_net.a");

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=darwin_net");
    println!("cargo:rustc-link-lib=framework=SystemConfiguration");
    println!("cargo:rustc-link-lib=framework=CoreFoundation");
}

fn build_windows() {
    println!("cargo:rerun-if-env-changed=WINDIVERT_DIR");
    let wd_dir = env::var("WINDIVERT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(r"C:\Users\nachr\tools\WinDivert-2.2.2-A\x64"));

    println!("cargo:rustc-link-search=native={}", wd_dir.display());
    println!("cargo:rustc-link-lib=WinDivert");
    println!("cargo:rustc-link-lib=version");
}
