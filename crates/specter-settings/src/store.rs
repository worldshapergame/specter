//! What was set, as it is kept on disk: one `NAME=value` a line. Reading forgives everything: a line that cannot be
//! read is left out and said, and a damaged file costs the usual values, never a crash.

use crate::knobs::knob;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The values that are set; a knob that is not in here has none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Values(pub BTreeMap<String, String>);

const HEAD: &str = "# Specter's settings, as its menu (numpad 8) left them. One NAME=value a line; the environment wins.\n";

fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

impl Values {
    /// From a file's text, with what was left out and why.
    pub fn parse(text: &str) -> (Self, Vec<String>) {
        let (mut values, mut left) = (BTreeMap::new(), Vec::new());
        for (number, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((name, value)) = line.split_once('=') else {
                left.push(format!("line {}: no NAME=value", number + 1));
                continue;
            };
            let name = name.trim();
            if !is_name(name) {
                left.push(format!("line {}: {name:?} is no name", number + 1));
                continue;
            }
            // Older presets wrote 2 for Anorix's usual two passes. It now means an unset knob.
            if name == "SPECTER_ANORIX_STACK" && value.trim() == "2" {
                values.remove(name);
                continue;
            }
            // A knob this build does not know is kept as it is, for a build that does
            let value = match knob(name) {
                Some(knob) => match knob.accept(value) {
                    Ok(value) => value,
                    Err(refusal) => {
                        left.push(format!("line {}: {}", number + 1, refusal.0));
                        continue;
                    }
                },
                None => value.trim().to_owned(),
            };
            values.insert(name.to_owned(), value);
        }
        (Values(values), left)
    }

    pub fn text(&self) -> String {
        let mut text = String::from(HEAD);
        for (name, value) in &self.0 {
            text.push_str(name);
            text.push('=');
            text.push_str(value);
            text.push('\n');
        }
        text
    }

    pub fn read(path: &Path) -> (Self, Vec<String>) {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Default::default(),
            Err(error) => (Values::default(), vec![format!("{}: {error}", path.display())]),
        }
    }

    /// Writes the whole file at once: another reader sees the old one or the new one, never half.
    pub fn write(&self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let mut new = path.as_os_str().to_owned();
        new.push(".new");
        let new = PathBuf::from(new);
        std::fs::write(&new, self.text())?;
        std::fs::rename(&new, path)
    }
}

/// Presets: files of the same kind in a folder of their own, one a preset, named as it is.
pub struct Presets {
    pub folder: PathBuf,
}

/// The name a preset may have: what can be a file's name anywhere, and nothing else.
pub fn preset_name(name: &str) -> Option<String> {
    let name = name.trim();
    let fine = |c: char| c.is_alphanumeric() || " -_.()".contains(c);
    let fine = !name.is_empty()
        && name.len() <= 40
        && name.chars().all(fine)
        && !name.starts_with('.')
        && !name.ends_with('.');
    fine.then(|| name.to_owned())
}

impl Presets {
    fn path(&self, name: &str) -> Option<PathBuf> {
        Some(self.folder.join(format!("{}.txt", preset_name(name)?)))
    }

    /// Their names, sorted.
    pub fn names(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(&self.folder) else { return Vec::new() };
        let mut names: Vec<String> = entries
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                (path.extension()? == "txt").then_some(())?;
                preset_name(path.file_stem()?.to_str()?)
            })
            .collect();
        names.sort_by_key(|name| name.to_lowercase());
        names
    }

    pub fn save(&self, name: &str, values: &Values) -> Result<(), String> {
        let path = self.path(name).ok_or_else(|| format!("{name:?} cannot be a preset's name"))?;
        values.write(&path).map_err(|error| format!("{}: {error}", path.display()))
    }

    pub fn load(&self, name: &str) -> Result<(Values, Vec<String>), String> {
        let path = self.path(name).ok_or_else(|| format!("{name:?} cannot be a preset's name"))?;
        if !path.exists() {
            return Err(format!("there is no preset {name:?}"));
        }
        Ok(Values::read(&path))
    }

    pub fn delete(&self, name: &str) -> Result<(), String> {
        let path = self.path(name).ok_or_else(|| format!("{name:?} cannot be a preset's name"))?;
        std::fs::remove_file(&path).map_err(|error| format!("{}: {error}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("specter-settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    #[test]
    fn forgiving() {
        let text = "# a note\nSPECTER_SCALE=0.5\nSPECTER_SCALE 0.7\nlower=1\nSPECTER_SHARP=nine\n\
                    SPECTER_FROM_LATER=whatever it is\n\nSPECTER_MODEL = f \n";
        let (values, left) = Values::parse(text);
        assert_eq!(values.0.get("SPECTER_SCALE").map(String::as_str), Some("0.5"));
        assert_eq!(values.0.get("SPECTER_MODEL").map(String::as_str), Some("f"));
        assert_eq!(values.0.get("SPECTER_FROM_LATER").map(String::as_str), Some("whatever it is"));
        assert!(!values.0.contains_key("SPECTER_SHARP"));
        assert_eq!(left.len(), 3, "{left:?}");
        // Binary rubbish costs nothing but the rubbish
        let (values, _) = Values::parse("\u{0}\u{fffd}=\nSPECTER_SCALE=1\n\u{7f}");
        assert_eq!(values.0.len(), 1);
    }

    #[test]
    fn there_and_back() {
        let folder = folder("file");
        let path = folder.join("specter_settings.txt");
        let (values, _) = Values::parse("SPECTER_SCALE=0.75\nSPECTER_NET=off\n");
        values.write(&path).unwrap();
        let (again, left) = Values::read(&path);
        assert_eq!(again, values);
        assert!(left.is_empty());
        assert_eq!(Values::read(&folder.join("none.txt")), Default::default());
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn presets() {
        let presets = Presets { folder: folder("presets") };
        assert!(presets.names().is_empty());
        let (values, _) = Values::parse("SPECTER_SCREEN=250\n");
        presets.save("Fast one", &values).unwrap();
        presets.save("another", &Values::default()).unwrap();
        assert_eq!(presets.names(), ["another", "Fast one"]);
        assert_eq!(presets.load("Fast one").unwrap().0, values);
        assert!(presets.load("missing").is_err());
        assert!(presets.save("../out", &values).is_err());
        assert!(presets.save("a/b", &values).is_err());
        assert!(presets.save("", &values).is_err());
        presets.delete("another").unwrap();
        assert_eq!(presets.names(), ["Fast one"]);
        let _ = std::fs::remove_dir_all(&presets.folder);
    }

    #[test]
    fn preset_keeps_specter_and_anorix() {
        let folder = folder("anorix-presets");
        let (mut settings, left) = crate::Settings::open(folder.clone());
        assert!(left.is_empty());
        let presets = settings.presets();
        let now = std::time::Instant::now();
        let (values, left) = Values::parse("SPECTER_SCALE=0.75\nSPECTER_MENU_LOOK=plain\n\
            SPECTER_ANORIX=on\nSPECTER_ANORIX_STACK=1\nSPECTER_ANORIX_DETAIL=0.5\n\
            SPECTER_ANORIX_COLOUR=1.5\nSPECTER_ANORIX_MODE=4\n");
        assert!(left.is_empty(), "{left:?}");
        assert!(settings.replace(values.clone(), now));
        presets.save("Both", settings.values()).unwrap();
        assert!(settings.replace(Values::default(), now));
        let (loaded, left) = presets.load("Both").unwrap();
        assert!(left.is_empty(), "{left:?}");
        assert!(settings.replace(loaded, now));
        assert_eq!(settings.values(), &values);

        // A preset from before Anorix, and the old way of writing two passes, still load.
        let (old, left) = Values::parse("SPECTER_SCALE=0.5\nSPECTER_ANORIX_STACK=2\n");
        assert!(left.is_empty(), "{left:?}");
        assert_eq!(old.0.get("SPECTER_SCALE").map(String::as_str), Some("0.5"));
        assert!(!old.0.contains_key("SPECTER_ANORIX_STACK"));
        assert!(!old.0.contains_key("SPECTER_ANORIX"));
        let _ = std::fs::remove_dir_all(folder);
    }
}
