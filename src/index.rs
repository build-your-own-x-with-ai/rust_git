use anyhow::Result;
use std::{collections::BTreeMap, fs, path::Path};

#[derive(Clone)]
pub struct IndexEntry { pub mode: String, pub oid: String }

pub struct Index { pub entries: BTreeMap<String, IndexEntry> }

impl Index {
    pub fn upsert(&mut self, path: &str, mode: &str, oid: &str) -> Result<()> {
        self.entries.insert(path.to_string(), IndexEntry { mode: mode.to_string(), oid: oid.to_string() });
        Ok(())
    }
    pub fn get(&self, path: &str) -> Option<&IndexEntry> { self.entries.get(path) }
    pub fn save(&self, repo_root: &Path) -> Result<()> {
        let p = repo_root.join(".git/rgit-index");
        let mut s = String::new();
        for (path, e) in &self.entries { s.push_str(&format!("{} {} {}\n", e.mode, path, e.oid)); }
        fs::write(p, s)?; Ok(())
    }
}

pub fn load(repo_root: &Path) -> Result<Index> {
    let p = repo_root.join(".git/rgit-index");
    if !p.exists() { return Ok(Index { entries: BTreeMap::new() }); }
    let s = fs::read_to_string(p)?;
    let mut map = BTreeMap::new();
    for line in s.lines() {
        if line.trim().is_empty() { continue; }
        let mut parts = line.split_whitespace();
        let mode = parts.next().unwrap_or("");
        let path = parts.next().unwrap_or("");
        let oid = parts.next().unwrap_or("");
        map.insert(path.to_string(), IndexEntry { mode: mode.to_string(), oid: oid.to_string() });
    }
    Ok(Index { entries: map })
}