//! Models: the `.mdl` (parts, materials), the `.vvd` (vertices) and the `.vtx` (triangles) beside it, in the pose they
//! were made in and at their finest detail. Moving models come from what the game draws, not from here.

use crate::bsp::Vertex;
use crate::bytes::{Bytes, Result, fail};
use crate::files::Files;

/// Triangles with one material, counter-clockwise seen from outside.
#[derive(Debug, Clone, Default)]
pub struct Mesh {
    /// Place in a row of [`Model::skins`].
    pub material: usize,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

#[derive(Debug, Clone, Default)]
pub struct Model {
    pub meshes: Vec<Mesh>,
    /// For each skin, the path (without ending) of each material.
    pub skins: Vec<Vec<String>>,
}

pub fn read(files: &Files, path: &str) -> Result<Model> {
    let stem = path.strip_suffix(".mdl").unwrap_or(path);
    let part = |ending: &str| files.read(&format!("{stem}.{ending}"));
    let Some(mdl) = part("mdl") else { return fail(format!("{stem}.mdl is not there")) };
    let Some(vvd) = part("vvd") else { return fail(format!("{stem}.vvd is not there")) };
    let vtx = ["dx90.vtx", "dx80.vtx", "sw.vtx", "vtx"].into_iter().find_map(part);
    let Some(vtx) = vtx else { return fail(format!("{stem} has no triangles")) };
    let (mdl, vvd, vtx) = (Bytes(&mdl), Bytes(&vvd), Bytes(&vtx));
    if mdl.array(0)? != *b"IDST" || vvd.array(0)? != *b"IDSV" {
        return fail(format!("{stem} is not a Source model"));
    }
    let version = mdl.u32(4)?;
    if !(44..=49).contains(&version) {
        return fail(format!("{stem} is a model of version {version}"));
    }
    let pool = vertices(vvd)?;
    Ok(Model { meshes: meshes(mdl, vtx, &pool)?, skins: skins(mdl, files)? })
}

fn skins(mdl: Bytes, files: &Files) -> Result<Vec<Vec<String>>> {
    let clean = |text: String| text.to_ascii_lowercase().replace('\\', "/");
    let first = mdl.index(208)?;
    let mut names = Vec::new();
    for i in 0..mdl.index(204)? {
        let at = first + i * 64;
        names.push(clean(mdl.text(at + mdl.index(at)?)?));
    }
    let mut folders = Vec::new();
    for record in mdl.records(mdl.index(216)?, mdl.index(212)?, 4)? {
        folders.push(clean(mdl.text(record.index(0)?)?));
    }
    // A material is looked for in each folder; the first that has it wins
    let found: Vec<String> = names
        .iter()
        .map(|name| {
            let paths =
                || folders.iter().map(|folder| format!("{folder}/{name}").replace("//", "/"));
            paths()
                .find(|path| files.read(&format!("materials/{path}.vmt")).is_some())
                .or_else(|| paths().next())
                .unwrap_or_else(|| name.clone())
        })
        .collect();
    let (across, rows) = (mdl.index(220)?, mdl.index(224)?);
    let mut skins = Vec::new();
    if across > 0 {
        for row in mdl.records(mdl.index(228)?, rows, across.saturating_mul(2))? {
            let pick = |i: usize| {
                let number = row.u16(i * 2)? as usize;
                Ok(found.get(number).cloned().unwrap_or_default())
            };
            skins.push((0..across).map(pick).collect::<Result<Vec<_>>>()?);
        }
    }
    if skins.is_empty() {
        skins.push(found);
    }
    Ok(skins)
}

/// All vertices at the finest detail, in the order the model counts them.
fn vertices(vvd: Bytes) -> Result<Vec<Vertex>> {
    let count = vvd.index(16)?;
    let (fixups, fixup_at, first) = (vvd.index(48)?, vvd.index(52)?, vvd.index(56)?);
    let read = |r: Bytes| {
        Ok(Vertex {
            position: r.vec3(16)?,
            normal: r.vec3(28)?,
            uv: [r.f32(40)?, r.f32(44)?],
            second: 0.0,
        })
    };
    if fixups == 0 {
        return vvd.records(first, count, 48)?.map(read).collect();
    }
    let mut out = Vec::new();
    for fixup in vvd.records(fixup_at, fixups, 12)? {
        let (source, many) = (fixup.index(4)?, fixup.index(8)?);
        if out.len() + many > count {
            return fail("a model with more vertices than it says");
        }
        let at = source.checked_mul(48).and_then(|at| at.checked_add(first));
        for record in vvd.records(at.unwrap_or(usize::MAX), many, 48)? {
            out.push(read(record)?);
        }
    }
    Ok(out)
}

fn meshes(mdl: Bytes, vtx: Bytes, pool: &[Vertex]) -> Result<Vec<Mesh>> {
    if vtx.u32(0)? != 7 {
        return fail("triangles of another version");
    }
    let mut out = Vec::new();
    let (parts, parts_at) = (mdl.index(232)?, mdl.index(236)?);
    let vtx_parts_at = vtx.index(32)?;
    for p in 0..parts.min(vtx.index(28)?) {
        let (part, vtx_part) = (parts_at + p * 16, vtx_parts_at + p * 8);
        // Of models that replace one another (a closed or open lid), the first
        if mdl.index(part + 4)? == 0 || vtx.index(vtx_part)? == 0 {
            continue;
        }
        let model = part + mdl.index(part + 12)?;
        let vtx_model = vtx_part + vtx.index(vtx_part + 4)?;
        if vtx.index(vtx_model)? == 0 {
            continue;
        }
        let finest = vtx_model + vtx.index(vtx_model + 4)?;
        let base = mdl.index(model + 84)? / 48;
        let (count, meshes_at) = (mdl.index(model + 72)?, model + mdl.index(model + 76)?);
        let vtx_meshes_at = finest + vtx.index(finest + 4)?;
        for m in 0..count.min(vtx.index(finest)?) {
            let (mesh, vtx_mesh) = (meshes_at + m * 116, vtx_meshes_at + m * 9);
            let first = base + mdl.index(mesh + 12)?;
            let mut indices = Vec::new();
            let groups_at = vtx_mesh + vtx.index(vtx_mesh + 4)?;
            for g in 0..vtx.index(vtx_mesh)? {
                group(vtx, groups_at + g * 25, first, pool.len(), &mut indices)?;
            }
            if !indices.is_empty() {
                out.push(compact(mdl.index(mesh)?, &indices, pool));
            }
        }
    }
    Ok(out)
}

/// One strip group's triangles, as places in the model's vertices.
fn group(vtx: Bytes, at: usize, first: usize, count: usize, out: &mut Vec<u32>) -> Result<()> {
    let (vertices, vertices_at) = (vtx.index(at)?, at + vtx.index(at + 4)?);
    let (total, indices_at) = (vtx.index(at + 8)?, at + vtx.index(at + 12)?);
    let strips_at = at + vtx.index(at + 20)?;
    let place = |n: usize| -> Result<u32> {
        let local = vtx.u16(indices_at + n * 2)? as usize;
        if n >= total || local >= vertices {
            return fail("a triangle outside its model");
        }
        let vertex = first + vtx.u16(vertices_at + local * 9 + 4)? as usize;
        if vertex >= count {
            return fail("a triangle outside its model");
        }
        Ok(vertex as u32)
    };
    for strip in vtx.records(strips_at, vtx.index(at + 16)?, 27)? {
        let (many, from) = (strip.index(0)?, strip.index(4)?);
        if strip.u8(18)? & 2 != 0 {
            for i in 0..many.saturating_sub(2) {
                let swap = i % 2;
                let corner = [from + i, from + i + 1 + swap, from + i + 2 - swap];
                let [a, b, c] = [place(corner[0])?, place(corner[1])?, place(corner[2])?];
                if a != b && b != c && a != c {
                    out.extend([a, b, c]);
                }
            }
        } else {
            for i in 0..many / 3 * 3 {
                out.push(place(from + i)?);
            }
        }
    }
    Ok(())
}

/// Keeps only the vertices a mesh uses, and turns its triangles: Source's are clockwise seen from outside.
fn compact(material: usize, indices: &[u32], pool: &[Vertex]) -> Mesh {
    let mut places = std::collections::HashMap::new();
    let mut mesh = Mesh { material, ..Mesh::default() };
    for corner in indices.chunks_exact(3) {
        for old in [corner[0], corner[2], corner[1]] {
            let new = *places.entry(old).or_insert_with(|| {
                mesh.vertices.push(pool[old as usize]);
                mesh.vertices.len() as u32 - 1
            });
            mesh.indices.push(new);
        }
    }
    mesh
}
