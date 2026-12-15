//! Finds a game file the way the engine does: the map's own files first, then loose ones, then the archives.

use crate::bytes::Result;
use crate::vpk::Vpk;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub struct Files {
    map: HashMap<String, Vec<u8>>,
    folders: Vec<PathBuf>,
    archives: Vec<Vpk>,
}

/// The archives that come with the game, in the order they are searched.
const ARCHIVES: [&str; 5] = [
    "garrysmod/garrysmod_dir.vpk",
    "sourceengine/hl2_textures_dir.vpk",
    "sourceengine/hl2_misc_dir.vpk",
    "platform/platform_misc_dir.vpk",
    "garrysmod/fallbacks_dir.vpk",
];

impl Files {
    /// `root` is the folder with the game's program in it.
    pub fn open(root: &Path) -> Result<Self> {
        let mut archives = Vec::new();
        for name in ARCHIVES {
            let path = root.join(name);
            if path.exists() {
                archives.push(Vpk::open(&path)?);
            }
        }
        let folders = vec![root.join("garrysmod"), root.join("sourceengine")];
        Ok(Files { map: HashMap::new(), folders, archives })
    }

    /// Puts a map's own files in front of all others.
    pub fn set_map(&mut self, files: HashMap<String, Vec<u8>>) {
        self.map = files;
    }

    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        let name = clean(name)?;
        if let Some(file) = self.map.get(&name) {
            return Some(file.clone());
        }
        for folder in &self.folders {
            if let Ok(file) = std::fs::read(folder.join(&name)) {
                return Some(file);
            }
        }
        self.archives.iter().find_map(|archive| archive.read(&name))
    }
}

/// Lower case, forward slashes, no doubled ones; `None` for a name that would leave the game's folders.
fn clean(name: &str) -> Option<String> {
    let mut out = String::with_capacity(name.len());
    for part in name.split(['/', '\\']).filter(|part| !part.is_empty() && *part != ".") {
        if part == ".." || part.contains(':') {
            return None;
        }
        if !out.is_empty() {
            out.push('/');
        }
        out.push_str(&part.to_ascii_lowercase());
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::clean;

    #[test]
    fn names_stay_inside_the_game() {
        assert_eq!(
            clean("Materials\\\\Brick//Wall.VMT").as_deref(),
            Some("materials/brick/wall.vmt")
        );
        assert_eq!(clean("../../secrets.txt"), None);
        assert_eq!(clean("c:/windows/x"), None);
    }
}
