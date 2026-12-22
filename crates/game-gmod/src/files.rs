//! Finds a game file the way the engine does: the map's own files first, then loose ones, then the archives.

use crate::bytes::Result;
use crate::keyvalues::{Value, parse};
use crate::vpk::Vpk;
use specter_core::say;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub struct Files {
    map: HashMap<String, crate::zip::Entry>,
    folders: Vec<PathBuf>,
    archives: Vec<Vpk>,
}

/// The folders the game comes with, in the order they are searched.
const FOLDERS: [&str; 3] = ["garrysmod", "sourceengine", "platform"];

/// All archives in a folder: what the game calls its content for maps made with another game's comes after its own, and
/// what is only there if nothing else is comes last.
fn archives(folder: &Path) -> Vec<PathBuf> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|file| file.path());
    let name = |path: &Path| path.file_name().map(|name| name.to_string_lossy().to_lowercase());
    let mut found: Vec<_> = files
        .filter_map(|path| {
            let name = name(&path).filter(|name| name.ends_with("_dir.vpk"))?;
            let turn =
                u8::from(name.starts_with("content")) + 2 * u8::from(name.starts_with("fallback"));
            Some((turn, name, path))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, _, path)| path).collect()
}

/// The other games' folders that the game is told to look into as well.
fn mounted(root: &Path) -> Vec<PathBuf> {
    let text = std::fs::read(root.join("garrysmod/cfg/mount.cfg")).unwrap_or_default();
    let listed = parse(&text).into_iter().filter_map(|(key, value)| match value {
        Value::Block(paths) if key == "mountcfg" => Some(paths),
        _ => None,
    });
    let paths = listed.flatten().filter_map(|(_, value)| match value {
        Value::Text(path) => Some(PathBuf::from(path)),
        Value::Block(_) => None,
    });
    paths.filter(|path| path.is_dir()).collect()
}

impl Files {
    #[cfg(windows)]
    pub(crate) fn into_audio(mut self) -> (HashMap<String, crate::zip::Entry>, Vec<PathBuf>, Vec<Vpk>) {
        self.map.retain(|name, _| name.starts_with("sound/"));
        (self.map, self.folders, self.archives)
    }

    /// `root` is the folder with the game's program in it.
    pub fn open(root: &Path) -> Result<Self> {
        let own = root.join("garrysmod");
        let added = std::fs::read_dir(own.join("addons")).into_iter().flatten().flatten();
        let mut folders: Vec<_> =
            added.map(|folder| folder.path()).filter(|f| f.is_dir()).collect();
        folders.sort();
        folders.extend(FOLDERS.map(|name| root.join(name)));
        folders.push(own.join("download"));
        folders.extend(mounted(root));
        // (what is only there if nothing else is comes last of all)
        let mut paths: Vec<_> = folders.iter().flat_map(|folder| archives(folder)).collect();
        paths.sort_by_key(|path| path.file_name().is_some_and(|name| name == "fallbacks_dir.vpk"));
        let mut archives = Vec::new();
        for path in paths {
            match Vpk::open(&path) {
                Ok(archive) => archives.push(archive),
                Err(error) => say!("{} is left out: {error}", path.display()),
            }
        }
        Ok(Files { map: HashMap::new(), folders, archives })
    }

    /// Puts a map's own files in front of all others.
    pub fn set_map(&mut self, files: HashMap<String, crate::zip::Entry>) {
        self.map = files;
    }

    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        let name = clean(name)?;
        if let Some(file) = self.map.get(&name).and_then(|entry| entry.read()) {
            return Some(file);
        }
        for folder in &self.folders {
            if let Ok(file) = std::fs::read(folder.join(&name)) {
                return Some(file);
            }
        }
        self.archives.iter().find_map(|archive| archive.read(&name))
    }

    /// Every file in the archives (loose files and a map's own are not among them).
    pub fn archived(&self) -> impl Iterator<Item = &str> {
        self.archives.iter().flat_map(Vpk::names)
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
