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

    let wd_dir = match env::var("WINDIVERT_DIR") {
        Ok(val) if !val.trim().is_empty() => {
            let p = PathBuf::from(val.trim());
            if p.join("WinDivert.lib").exists() {
                p
            } else if p.join("x64").join("WinDivert.lib").exists() {
                p.join("x64")
            } else {
                p
            }
        }
        _ => {
            let manifest_dir =
                PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR not set"));
            let repo_root = manifest_dir.parent().unwrap_or(&manifest_dir);
            repo_root
                .join("build")
                .join("deps")
                .join("WinDivert-2.2.2-A")
                .join("x64")
        }
    };

    if !wd_dir.join("WinDivert.lib").exists() {
        panic!(
            "WinDivert.lib not found in '{}'. Run .\\scripts\\build-windows.ps1 to download WinDivert 2.2.2-A automatically, or set WINDIVERT_DIR to your WinDivert x64 directory.",
            wd_dir.display()
        );
    }

    println!("cargo:rustc-link-search=native={}", wd_dir.display());
    println!("cargo:rustc-link-lib=WinDivert");
    println!("cargo:rustc-link-lib=version");
}
