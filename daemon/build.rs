use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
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
