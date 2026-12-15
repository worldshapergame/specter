# What Specter builds on

| Part | Used for | Licence |
|---|---|---|
| [DXVK](https://github.com/doitsujin/dxvk) 3.2.1 | Direct3D 9 on Vulkan; built from source with the patches in `patches/dxvk` | zlib/libpng |
| [ash](https://github.com/ash-rs/ash) | Vulkan from Rust | MIT or Apache-2.0 |
| [windows-rs](https://github.com/microsoft/windows-rs) | Windows from Rust | MIT or Apache-2.0 |

DXVK's own licence and those of what it includes are in `third_party/dxvk`.

## Rules for contributions

- No leaked source code of any game or engine, and nothing written from it.
- No code under the GPL or another licence that would bind all of Specter.
- No vendor binaries, game files or keys in this repository.
