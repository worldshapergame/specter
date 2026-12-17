//! Compiles the menu's own shaders (this crate's shaders/*.slang) to SPIR-V with slangc, as specter-render does its own:
//! Specter's shaders folder is on the include path, to be read, never changed.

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
    // (where cargo runs this, read now: `env!` would keep where this program was built, and cargo runs the same one for
    // every checkout of the workspace that shares a target folder)
    let here = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let (own, specter) = (here.join("shaders"), here.join("../../shaders"));
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed={}", own.display());
    println!("cargo:rerun-if-env-changed=SLANGC");
    println!("cargo:rerun-if-env-changed=VULKAN_SDK");
    // (one kernel, in four steps)
    {
        let name = "menu";
        let file = own.join(name).with_extension("slang");
        println!("cargo:rerun-if-changed={}", file.display());
        let spirv = out.join(name).with_extension("spv");
        let mut command = Command::new(slangc());
        command
            .arg(&file)
            .args(["-target", "spirv", "-profile", "spirv_1_5", "-entry", "main"])
            .args([
                "-stage",
                "compute",
                "-O2",
                "-fvk-use-scalar-layout",
                "-fvk-use-entrypoint-name",
            ])
            .args(["-matrix-layout-row-major", "-I"])
            .arg(&own)
            .arg("-I")
            .arg(&specter)
            .arg("-o")
            .arg(&spirv);
        match command.output() {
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
