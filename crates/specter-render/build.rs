//! Compiles shaders/*.slang that have an entry point (`[shader("compute")]`) to SPIR-V with slangc, found through
//! SLANGC, the Vulkan SDK or the path.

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
    let shaders = here.join("../../shaders");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed={}", shaders.display());
    println!("cargo:rerun-if-env-changed=SLANGC");
    println!("cargo:rerun-if-env-changed=VULKAN_SDK");
    // What the recogniser learned, the grain of what is recognised, and what draws textures finer and finer still; a build
    // without goes by what a game says of its surfaces, and draws them as they are
    let learned = [
        ("matter", "net.bin"),
        ("matter", "grain.bin"),
        ("upscale", "span.bin"),
        ("upscale", "dat.bin"),
    ];
    for (folder, name) in learned {
        let learned = shaders.join("../data").join(folder).join(name);
        // An absent optional model would invalidate the entire shader build
        // every time. Watch its directory for the file to appear instead.
        let watch = learned.ancestors().find(|p| p.exists()).unwrap_or(&learned);
        println!("cargo:rerun-if-changed={}", watch.display());
        let learned = std::fs::read(learned).unwrap_or_default();
        std::fs::write(out.join(name), learned).expect("a place for what is learned");
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(&shaders)
        .expect("the shaders folder")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ending| ending == "slang"))
        .collect();
    files.sort();
    for file in files {
        println!("cargo:rerun-if-changed={}", file.display());
        let text = std::fs::read_to_string(&file).expect("a shader");
        if !text.contains("[shader(\"compute\")]") {
            continue;
        }
        let spirv = out.join(file.file_stem().unwrap()).with_extension("spv");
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
            .arg(&shaders);
        // (only a kernel that uses the matrix units asks for them: the rest load on any card)
        if text.contains("CoopMat") {
            command.args(["-capability", "spvCooperativeMatrixKHR+spvGroupNonUniformBallot"]);
        }
        command.arg("-o").arg(&spirv);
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
