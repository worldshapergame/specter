//! Compiles the presenter's kernels (shaders/*.slang beside this file) to SPIR-V with slangc, found through SLANGC, the
//! Vulkan SDK or the path, as specter-render's are.

use std::path::PathBuf;
use std::process::Command;

fn slangc() -> PathBuf {
    let name = if cfg!(windows) { "slangc.exe" } else { "slangc" };
    if let Some(path) = std::env::var_os("SLANGC") {
        return path.into();
    }
    let sdk = std::env::var_os("VULKAN_SDK").map(PathBuf::from);
    let candidates =
        sdk.iter().flat_map(|sdk| [sdk.join("Bin").join(name), sdk.join("bin").join(name)]);
    candidates.into_iter().find(|path| path.exists()).unwrap_or_else(|| name.into())
}

fn main() {
    let here = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-env-changed=SLANGC");
    println!("cargo:rerun-if-env-changed=VULKAN_SDK");
    // (one kernel now; each further one is compiled the same way)
    let kernels = ["warp"];
    for name in kernels.iter().copied() {
        let file = here.join("shaders").join(name).with_extension("slang");
        println!("cargo:rerun-if-changed={}", file.display());
        let spirv = out.join(name).with_extension("spv");
        let result = Command::new(slangc())
            .arg(&file)
            .args([
                "-target",
                "spirv",
                "-profile",
                "spirv_1_5",
                "-entry",
                "main",
                "-stage",
                "compute",
            ])
            .args(["-O2", "-fvk-use-entrypoint-name", "-o"])
            .arg(&spirv)
            .output();
        match result {
            Ok(result) if result.status.success() => {}
            Ok(result) => panic!(
                "{}:\n{}{}",
                file.display(),
                String::from_utf8_lossy(&result.stderr),
                String::from_utf8_lossy(&result.stdout)
            ),
            Err(error) => {
                panic!("slangc does not start ({error}): install the Vulkan SDK or set SLANGC")
            }
        }
    }
}
