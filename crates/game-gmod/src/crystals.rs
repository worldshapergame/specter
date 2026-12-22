//! Material metadata from the local add-on. The depth range is restored after the draw.
//! A token is an exact binary fraction and refers to values, never a model or map.
use specter_core::glass::Crystal;
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

pub fn token([near, far]: [f32; 2]) -> Option<u32> {
    let n = near.to_bits().wrapping_sub(0x34800000);
    (far == 1.0 && n < 0x800000).then_some(n)
}

#[derive(Default)]
pub struct Catalogue {
    values: HashMap<u32, Crystal>,
    failed: Option<Instant>,
}

fn row(line: &str) -> Option<(u32, Crystal)> {
    let mut fields = line.split_whitespace();
    let token: u32 = fields.next()?.parse().ok()?;
    let ior = fields.next()?.parse().ok()?;
    let mut f = || fields.next()?.parse::<f32>().ok();
    let value = Crystal {
        ior, dispersion: f()?, saturation: f()?, tint: [f()?, f()?, f()?],
        depth: f()?, roughness: f()?,
    }.checked()?;
    (token < 0x800000 && fields.next().is_none()).then_some((token, value))
}

impl Catalogue {
    pub fn get(&mut self, root: &Path, token: u32) -> Option<Crystal> {
        if let Some(value) = self.values.get(&token) {
            return Some(*value);
        }
        // Only a new optical recipe needs IO. A partial write is retried.
        if self.failed.is_some_and(|t| t.elapsed() < Duration::from_millis(100)) {
            return None;
        }
        self.failed = Some(Instant::now());
        let path = root.join("garrysmod/data/specter_crystals.txt");
        if path.metadata().ok()?.len() > 8 * 1024 * 1024 {
            return None;
        }
        let text = std::fs::read_to_string(path).ok()?;
        let values: HashMap<_, _> = text.lines().filter_map(row).collect();
        let crystal = *values.get(&token)?;
        self.values = values;
        self.failed = None;
        specter_core::say!("crystal declaration {token} {crystal:?} ({} recipes)", self.values.len());
        Some(crystal)
    }
}
