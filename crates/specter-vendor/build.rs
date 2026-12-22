//! NVIDIA's part is built in only where `SPECTER_DLSS_SDK` names a copy of the DLSS SDK (github.com/NVIDIA/DLSS), and
//! AMD's only where `SPECTER_FSR_SDK` names a copy of the FidelityFX SDK (github.com/GPUOpen-LibrariesAndSDKs/
//! FidelityFX-SDK, MIT; only its headers are used here: its libraries are loaded when Specter runs). None of their
//! files are in this repository.

use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=SPECTER_DLSS_SDK");
    println!("cargo:rerun-if-env-changed=SPECTER_FSR_SDK");
    println!("cargo:rerun-if-changed=src/ngx.cpp");
    println!("cargo:rerun-if-changed=src/fsr.cpp");
    // (where cargo runs this, read now: `env!` would keep where this program was built, and cargo runs the same one for
    // every checkout of the workspace that shares a target folder)
    let here = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let vulkan = here.join("../../third_party/dxvk/include/vulkan/include");
    let windows = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows");
    // A project-local SDK keeps Windows rebuilds from silently dropping Ray Reconstruction
    // when Cargo is started outside the developer shell. An explicit setting still wins.
    let local = here.join("../../.sdks/DLSS");
    let dlss = if windows && std::env::var_os("SPECTER_DLSS_SDK").is_none() {
        let header = local.join("include/nvsdk_ngx_vk.h");
        let library = local.join("lib/Windows_x86_64/x64/nvsdk_ngx_d.lib");
        println!("cargo:rerun-if-changed={}", header.display());
        println!("cargo:rerun-if-changed={}", library.display());
        (header.is_file() && library.is_file()).then_some(local)
    } else {
        sdk("SPECTER_DLSS_SDK")
    };
    if let Some(sdk) = dlss {
        nvidia(&sdk, &vulkan, windows);
    }
    // (AMD's library for Vulkan is made for Windows; under Linux it runs inside Proton, with Specter)
    if let Some(sdk) = sdk("SPECTER_FSR_SDK").filter(|_| windows) {
        amd(&sdk, &vulkan);
    }
}

fn sdk(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|sdk| !sdk.is_empty()).map(PathBuf::from)
}

fn nvidia(sdk: &Path, vulkan: &Path, windows: bool) {
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .file("src/ngx.cpp")
        .include(vulkan)
        .include(sdk.join("include"))
        .flag_if_supported("/EHsc")
        .warnings(false)
        .compile("specter_ngx");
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

fn amd(sdk: &Path, vulkan: &Path) {
    let kit = sdk.join("Kits/FidelityFX");
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .file("src/fsr.cpp")
        .include(vulkan)
        .include(kit.join("api/include"))
        .include(kit.join("framegeneration/include"))
        .flag_if_supported("/EHsc")
        .warnings(false)
        .compile("specter_fsr");
    println!("cargo:rustc-cfg=fsr");
}
