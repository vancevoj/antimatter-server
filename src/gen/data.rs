//! Finds the files of world generation: in the world's data packs first, then in the extract of the game's own data that Calcite keeps.
//! Nothing of it is part of this plugin.

use super::json::Json;
use std::collections::HashMap;
use std::path::Path;

/// Files by their path below `data/`, without `.json`.
#[derive(Default)]
pub struct Data {
    files: HashMap<String, Vec<u8>>,
}

/// `overworld/offset` in `density_function` is `minecraft/worldgen/density_function/overworld/offset`.
fn path(kind: &str, id: &str) -> String {
    let (space, name) = id.split_once(':').unwrap_or(("minecraft", id));
    format!("{space}/worldgen/{kind}/{name}")
}

impl Data {
    pub fn get(&self, kind: &str, id: &str) -> Option<Json> {
        Json::parse(std::str::from_utf8(self.files.get(&path(kind, id))?).ok()?)
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    fn put(&mut self, name: &str, body: impl FnOnce() -> Option<Vec<u8>>) {
        let Some(p) = name.strip_prefix("data/").and_then(|p| p.strip_suffix(".json")) else { return };
        if !["/worldgen/density_function/", "/worldgen/noise/", "/worldgen/noise_settings/"].iter().any(|k| p.contains(k)) {
            return;
        }
        if let Some(b) = body() {
            self.files.insert(p.to_string(), b);
        }
    }

    /// What is added later counts more.
    pub fn add(&mut self, file: &Path) {
        if file.is_dir() {
            self.folder(file, "");
        } else if let Ok(b) = std::fs::read(file) {
            self.zip(&b);
        }
    }

    fn folder(&mut self, root: &Path, below: &str) {
        let Ok(all) = std::fs::read_dir(root.join(below)) else { return };
        for e in all.flatten() {
            let Ok(name) = e.file_name().into_string() else { continue };
            let p = if below.is_empty() { name } else { format!("{below}/{name}") };
            match e.file_type() {
                Ok(t) if t.is_dir() && p.matches('/').count() < 12 => self.folder(root, &p),
                Ok(t) if t.is_file() => self.put(&p, || std::fs::read(root.join(&p)).ok()),
                _ => {}
            }
        }
    }

    fn zip(&mut self, b: &[u8]) {
        let u16_at = |i: usize| b.get(i..i + 2).map(|c| u16::from_le_bytes(c.try_into().unwrap()) as usize);
        let u32_at = |i: usize| b.get(i..i + 4).map(|c| u32::from_le_bytes(c.try_into().unwrap()) as usize);
        // The directory at the end, if there is one.
        let end = (0..=b.len().saturating_sub(22)).rev().take(70_000).find(|&i| b[i..].starts_with(b"PK\x05\x06"));
        if let Some(e) = end {
            let mut at = u32_at(e + 16).unwrap_or(b.len());
            while b.get(at..at + 4) == Some(b"PK\x01\x02") {
                let mut one = || -> Option<usize> {
                    let (way, packed, n, extra, more, head) = (u16_at(at + 10)?, u32_at(at + 20)?, u16_at(at + 28)?, u16_at(at + 30)?, u16_at(at + 32)?, u32_at(at + 42)?);
                    let name = std::str::from_utf8(b.get(at + 46..at + 46 + n)?).ok()?;
                    let from = head + 30 + u16_at(head + 26)? + u16_at(head + 28)?;
                    self.put(name, || open(way, b.get(from..from + packed)?));
                    Some(at + 46 + n + extra + more)
                };
                let Some(next) = one() else { return };
                at = next;
            }
            return;
        }
        // Entries one after the other. Behind each stands how long it was.
        let mut at = 0;
        while b.get(at..at + 4) == Some(b"PK\x03\x04") {
            let (Some(flags), Some(way), Some(size), Some(n), Some(extra)) = (u16_at(at + 6), u16_at(at + 8), u32_at(at + 18), u16_at(at + 26), u16_at(at + 28)) else { return };
            let from = at + 30 + n + extra;
            let Some(name) = b.get(at + 30..at + 30 + n).and_then(|n| std::str::from_utf8(n).ok()) else { return };
            let (size, behind) = if flags & 8 != 0 && size == 0 {
                let Some(size) = (from..b.len().saturating_sub(15)).find(|&i| b[i..].starts_with(b"PK\x07\x08") && u32_at(i + 8) == Some(i - from)).map(|i| i - from) else { return };
                (size, 16)
            } else {
                (size, if flags & 8 != 0 { 16 } else { 0 })
            };
            self.put(name, || open(way, b.get(from..from + size)?));
            at = from + size + behind;
        }
    }
}

fn open(way: usize, b: &[u8]) -> Option<Vec<u8>> {
    match way {
        0 => Some(b.to_vec()),
        8 => crate::pack::inflate(b, 16 << 20),
        _ => None,
    }
}
