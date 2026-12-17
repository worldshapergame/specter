//! NVIDIA's part is built in only where `SPECTER_DLSS_SDK` names a copy of the DLSS SDK (github.com/NVIDIA/DLSS). None of
//! its files are in this repository.

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=SPECTER_DLSS_SDK");
    println!("cargo:rerun-if-changed=src/ngx.cpp");
    let Some(sdk) = std::env::var_os("SPECTER_DLSS_SDK").filter(|sdk| !sdk.is_empty()) else {
        return;
    };
    let sdk = PathBuf::from(sdk);
    // (where cargo runs this, read now: `env!` would keep where this program was built, and cargo runs the same one for
    // every checkout of the workspace that shares a target folder)
    let here = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let vulkan = here.join("../../third_party/dxvk/include/vulkan/include");
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .file("src/ngx.cpp")
        .include(vulkan)
        .include(sdk.join("include"))
        .flag_if_supported("/EHsc")
        .warnings(false)
        .compile("specter_ngx");
    let windows = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows");
    let (folder, library) = match windows {
        // (the one for programs that share the C library, as Rust's do)
        true => ("lib/Windows_x86_64/x64", "nvsdk_ngx_d"),
        false => ("lib/Linux_x86_64", "nvsdk_ngx"),
    };
    println!("cargo:rustc-link-search=native={}", sdk.join(folder).display());
    println!("cargo:rustc-link-lib=static={library}");
    if windows {
        for system in ["advapi32", "user32", "shell32", "ole32", "version"] {
            println!("cargo:rustc-link-lib={system}");
        }
    }
    println!("cargo:rustc-cfg=ngx");
}
