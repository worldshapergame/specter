# What Specter builds on

| Part | Used for | Licence |
|---|---|---|
| [DXVK](https://github.com/doitsujin/dxvk) 3.2.1 | Direct3D 9 on Vulkan; built from source with the patches in `patches/dxvk` | zlib/libpng |
| [ash](https://github.com/ash-rs/ash) | Vulkan from Rust | MIT or Apache-2.0 |
| [gpu-allocator](https://github.com/Traverse-Research/gpu-allocator) | Graphics memory | MIT or Apache-2.0 |
| [bytemuck](https://github.com/Lokathor/bytemuck), [memmap2](https://github.com/RazrFalcon/memmap2-rs), [lzma-rs](https://github.com/gendx/lzma-rs), [png](https://github.com/image-rs/image-png) | Reading and writing files | MIT, some also Apache-2.0 or Zlib |
| [Slang](https://github.com/shader-slang/slang) | Compiles the kernels; only at build time | Apache-2.0 with LLVM exception |
| [windows-rs](https://github.com/microsoft/windows-rs) | Windows from Rust | MIT or Apache-2.0 |
| [Inter](https://github.com/rsms/inter) 4.1, Regular and SemiBold, cut down to Latin in `crates/specter-ui/fonts` | The menu's letters | SIL Open Font License 1.1, in `crates/specter-ui/fonts/OFL.txt` |
| [fontdue](https://github.com/mooman219/fontdue) | Draws the menu's letters | MIT, Apache-2.0 or Zlib |
| [CIE](https://cie.co.at/data-tables) tables of how eyes see colour, and of daylight, in `data/spectral` | The eight wavelengths and their colours; read by `tools/spectral` and a test, not by what is installed | CC BY-SA 4.0, for those tables only |
| [colour-science](https://github.com/colour-science/colour): the 24 colours of the ColorChecker as Ohta measured them (the values ISO 17321-1 gives), every 5 nm, in `data/colour/colorchecker.csv` | What the colours on the screen are checked against, by `proof` and a test; not by what is installed | BSD-3-Clause, Copyright 2013 Colour Developers, in `data/colour/LICENSE-colour-science.txt` |
| [refractiveindex.info](https://refractiveindex.info) database | What six bare metals give back of each wavelength, worked out by `tools/spectral/metals.py`; how ten clear things slow and take light and how eight metals give it back (n and k), by `tools/spectral/optics.py`, each page named there | CC0 |
| [ambientCG](https://ambientcg.com) and [Poly Haven](https://polyhaven.com) scans | What `tools/matter` learns materials from; fetched by whoever trains it, not in this repository | CC0 |
| [PBRify](https://github.com/Kim2091/PBRify_Remix) by Kim2091: the SPAN upscaler `4x-PBRify_UpscalerSPANV4`, its weights merged and halved in `data/upscale/span.bin` by `tools/matter/export_span.py` | Draws textures four times finer soon after they are first seen | CC0 |
| [PBRify](https://github.com/Kim2091/PBRify_Remix) by Kim2091: the DAT upscaler `4x-PBRify_UpscalerV4`, its weights halved in `data/upscale/dat.bin` by `tools/matter/export_dat.py` | Draws the textures seen most, finer still, in the card's spare time | CC0 |
| [NVIDIA DLSS SDK](https://github.com/NVIDIA/DLSS) | Ray Reconstruction and Frame Generation; optional, fetched by whoever builds it, not in this repository | [NVIDIA RTX SDKs licence](https://github.com/NVIDIA/DLSS/blob/main/LICENSE.txt) |
| [AMD FidelityFX SDK](https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK) | FSR Frame Generation; its headers at build time, its signed libraries loaded when Specter runs; optional, fetched by whoever builds it, not in this repository | MIT |
| Anorix | Works on the cleaned picture; optional, loaded from an `anorix` folder beside Specter's DLLs when Specter runs. Not in this repository; a release may carry it. What is in its folder keeps its own licences (NVIDIA's DLSS Neural Rendering library, ZLUDA, kernels from GPL-3 code) | its own |

DXVK's own licence and those of what it includes are in `third_party/dxvk`.

## Rules for contributions

- No leaked source code of any game or engine, and nothing written from it.
- No code under the GPL or another licence that would bind all of Specter.
- No vendor binaries, game files or keys in this repository; nothing of Anorix or ZLUDA either (only a release made with `--anorix` carries them, beside Specter's DLLs).
