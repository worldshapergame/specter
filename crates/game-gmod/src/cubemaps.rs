//! Read the engine's *baked* reflection samples. Source stores each VTF
//! in D3D cube order. Convert once, at map load, into Specter's sky layout.
use crate::files::Files;
use crate::vtf::{self, Format};
use specter_core::scene::{Pixels, ReflectionProbe, Scene, Texture};
use std::sync::Arc;

// Map an integer direction to a source texel. The same mapping also
// gives the adjacent face for the one-pixel filter border on each side.
fn texel([x, y, z]: [i32; 3], n: i32) -> usize {
    let (a, b, c) = (x.abs(), y.abs(), z.abs());
    let (face, u, v, major) = if a >= b && a >= c {
        if x > 0 { (0, -z, -y, a) } else { (1, z, -y, a) }
    } else if b >= c {
        if y > 0 { (2, x, z, b) } else { (3, x, -z, b) }
    } else if z > 0 {
        (4, x, -y, c)
    } else {
        (5, -x, -y, c)
    };
    let coord = |value: i32| ((value + major) * n / (2 * major)).clamp(0, n - 1);
    ((face * n + coord(v)) * n + coord(u)) as usize
}

fn read(files: &Files, path: String) -> Option<Texture> {
    let bytes = files.read(&path)?;
    let v = vtf::read(&bytes).ok()?;
    let n = v.width;
    if v.faces != 6 || n == 0 || n != v.height || (n + 2) * 3 > 16384 {
        return None;
    }
    let raw = v.mips.first()?;
    let (pixels, stride, data) = if v.format == Format::Rgba16F {
        let mut data = raw.clone();
        for channel in data.chunks_exact_mut(2) {
            // Non-finite and negative radiance must not enter the path history.
            if u16::from_le_bytes([channel[0], channel[1]]) >= 0x7c00 {
                channel.fill(0);
            }
        }
        (Pixels::Rgba16F, 8, data)
    } else {
        let mut data = Vec::with_capacity(n * n * 24);
        for face in raw.chunks_exact(v.format.bytes(n, n)) {
            for pixel in vtf::to_rgba(v.format, n, n, face)? {
                data.extend_from_slice(&pixel);
            }
        }
        (Pixels::Rgba8, 4, data)
    };
    // Compilers also ship six opaque black placeholder faces for unbuilt probes.
    if data.len() != 6 * n * n * stride
        || data.chunks_exact(stride).all(|p| p[..stride * 3 / 4].iter().all(|&b| b == 0))
    {
        return None;
    }

    let tile = n + 2;
    let mut atlas = vec![0u8; 6 * tile * tile * stride];
    for face in 0..6 {
        let axis = face % 3;
        for row in 0..tile {
            for col in 0..tile {
                let mut d = [0; 3];
                d[axis] = if face < 3 { n as i32 } else { -(n as i32) };
                d[(axis + 1) % 3] = 2 * col as i32 - n as i32 - 1;
                d[(axis + 2) % 3] = n as i32 + 1 - 2 * row as i32;
                let src = texel(d, n as i32) * stride;
                let dst = ((face / 3 * tile + row) * 3 * tile + axis * tile + col) * stride;
                atlas[dst..dst + stride].copy_from_slice(&data[src..src + stride]);
            }
        }
    }
    Some(Texture {
        name: path,
        width: (tile * 3) as u32,
        height: (tile * 2) as u32,
        pixels,
        color: true,
        mips: Arc::new(vec![atlas]),
    })
}

pub fn load(files: &Files, map: &str, samples: &[[i32; 3]], scene: &mut Scene) {
    let mut hdr = 0;
    let find = |name: &str| {
        ["hdr.vtf", "vtf"].into_iter()
            .find_map(|ext| read(files, format!("materials/maps/{map}/{name}.{ext}")))
    };
    let mut add = |scene: &mut Scene, position, texture: Texture| {
        hdr += usize::from(texture.pixels == Pixels::Rgba16F);
        scene.reflection_probes.push(ReflectionProbe {
            position,
            texture: scene.textures.len() as u32,
        });
        scene.textures.push(texture);
    };
    for &[x, y, z] in samples {
        if let Some(texture) = find(&format!("c{x}_{y}_{z}")) {
            add(scene, [x as f32, y as f32, z as f32], texture);
        }
    }
    if scene.reflection_probes.is_empty()
        && let Some(texture) = find("cubemapdefault")
    {
        add(scene, [0.0; 3], texture);
    }
    specter_core::say!("{map}: {} usable game cubemaps ({hdr} HDR) for {} locations",
        scene.reflection_probes.len(), samples.len());
}
