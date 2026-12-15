//! Valve's archives: a `name_dir.vpk` with the list of files, and `name_000.vpk` onwards with what is in them.

use crate::bytes::{Bytes, Result, fail};
use memmap2::Mmap;
use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The archive number of a file kept in the `_dir` file itself.
const IN_DIRECTORY: u16 = 0x7FFF;

struct Entry {
    /// Where the file's first bytes are in the directory, and how many.
    preload: (usize, usize),
    archive: u16,
    offset: usize,
    length: usize,
}

pub struct Vpk {
    directory: Mmap,
    /// Where files kept in the `_dir` file begin.
    data: usize,
    path: String,
    entries: HashMap<String, Entry>,
    archives: Vec<OnceLock<Option<Mmap>>>,
}

fn map(path: &Path) -> Result<Mmap> {
    let file = File::open(path)?;
    // SAFETY: the game's archives are only read while it runs; the Steam client does not change them under it.
    Ok(unsafe { Mmap::map(&file)? })
}

impl Vpk {
    pub fn open(path: &Path) -> Result<Self> {
        let directory = map(path)?;
        let bytes = Bytes(&directory);
        if bytes.u32(0)? != 0x55AA_1234 {
            return fail(format!("{} is not a VPK", path.display()));
        }
        let header = match bytes.u32(4)? {
            1 => 12,
            2 => 28,
            other => return fail(format!("{}: VPK version {other}", path.display())),
        };
        let data = header + bytes.u32(8)? as usize;
        let mut entries = HashMap::new();
        let mut archives = 0;
        let mut at = header;
        let next = |at: &mut usize| -> Result<String> {
            let text = bytes.text(*at)?;
            let raw = bytes.0[*at..].iter().position(|&b| b == 0).unwrap_or(0);
            *at += raw + 1;
            Ok(text)
        };
        // Three nested lists: extensions, folders in each, names in each; an empty text ends a list
        loop {
            let extension = next(&mut at)?;
            if extension.is_empty() {
                break;
            }
            loop {
                let folder = next(&mut at)?;
                if folder.is_empty() {
                    break;
                }
                loop {
                    let name = next(&mut at)?;
                    if name.is_empty() {
                        break;
                    }
                    let preload = bytes.u16(at + 4)? as usize;
                    let archive = bytes.u16(at + 6)?;
                    let offset = bytes.u32(at + 8)? as usize;
                    let length = bytes.u32(at + 12)? as usize;
                    at += 18;
                    let file = match folder.as_str() {
                        " " => format!("{name}.{extension}"),
                        folder => format!("{folder}/{name}.{extension}"),
                    };
                    if archive != IN_DIRECTORY {
                        archives = archives.max(archive as usize + 1);
                    }
                    let entry = Entry { preload: (at, preload), archive, offset, length };
                    entries.insert(file.to_ascii_lowercase(), entry);
                    at += preload;
                }
            }
        }
        let path = path.to_string_lossy().into_owned();
        let path = path.strip_suffix("_dir.vpk").unwrap_or(&path).to_owned();
        let archives = (0..archives).map(|_| OnceLock::new()).collect();
        Ok(Vpk { directory, data, path, entries, archives })
    }

    /// One file's bytes; `name` in lower case with forward slashes.
    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        let entry = self.entries.get(name)?;
        let bytes = Bytes(&self.directory);
        let mut out = bytes.slice(entry.preload.0, entry.preload.1).ok()?.0.to_vec();
        if entry.length > 0 {
            let part = if entry.archive == IN_DIRECTORY {
                bytes.slice(self.data.checked_add(entry.offset)?, entry.length).ok()?
            } else {
                let archive = self.archives.get(entry.archive as usize)?.get_or_init(|| {
                    map(&PathBuf::from(format!("{}_{:03}.vpk", self.path, entry.archive))).ok()
                });
                Bytes(archive.as_ref()?).slice(entry.offset, entry.length).ok()?
            };
            out.extend_from_slice(part.0);
        }
        Some(out)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }
}
