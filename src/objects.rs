use anyhow::{Context, Result};
use flate2::{write::ZlibEncoder, Compression, read::ZlibDecoder};
use sha1::{Digest, Sha1};
use std::{fs, io::{Read, Write}, path::{Path, PathBuf}};

fn git_dir(repo_root: &Path) -> PathBuf { repo_root.join(".git") }

pub fn hash_blob_bytes(bytes: &[u8]) -> String {
    let header = format!("blob {}\0", bytes.len());
    let mut hasher = Sha1::new();
    hasher.update(header.as_bytes());
    hasher.update(bytes);
    hex(hasher.finalize().as_slice())
}

pub fn write_blob(repo_root: &Path, file: &Path) -> Result<String> {
    let data = fs::read(file).with_context(|| format!("read file {}", file.display()))?;
    write_object(repo_root, "blob", &data)
}

pub fn write_tree_from_index(repo_root: &Path, idx: &crate::index::Index) -> Result<String> {
    // Build directory structure
    let mut entries_by_dir: std::collections::BTreeMap<String, Vec<(String, String, String)>> = std::collections::BTreeMap::new();
    for (path, item) in idx.entries.iter() {
        let mut parts = path.split('/').collect::<Vec<_>>();
        let file = parts.pop().unwrap().to_string();
        let dir = parts.join("/");
        entries_by_dir.entry(dir).or_default().push((item.mode.clone(), file, item.oid.clone()));
    }
    // Recursively create trees
    fn build_tree(repo_root: &Path, dir: &str, map: &std::collections::BTreeMap<String, Vec<(String, String, String)>>) -> Result<String> {
        // Collect subtree oids first
        let mut items: Vec<(String, String, String)> = Vec::new();
        // files
        if let Some(files) = map.get(dir) { items.extend(files.clone()); }
        // subdirs
        let prefix = if dir.is_empty() { String::new() } else { format!("{}/", dir) };
        let mut subdirs: Vec<String> = Vec::new();
        for k in map.keys() { if k.starts_with(&prefix) { let rest = &k[prefix.len()..]; if !rest.is_empty() && !rest.contains('/') { subdirs.push(rest.to_string()); } } }
        subdirs.sort(); subdirs.dedup();
        for sd in subdirs {
            let subdir_path = if dir.is_empty() { sd.clone() } else { format!("{}/{}", dir, sd) };
            let subtree_oid = build_tree(repo_root, &subdir_path, map)?;
            items.push(("40000".to_string(), sd, subtree_oid));
        }
        // Encode tree payload
        let mut payload = Vec::new();
        // Sort entries by filename for determinism
        items.sort_by(|a,b| a.1.cmp(&b.1));
        for (mode, name, oidhex) in items {
            payload.extend_from_slice(format!("{} {}\0", mode, name).as_bytes());
            let raw = hex_to_bytes(&oidhex);
            payload.extend_from_slice(&raw);
        }
        write_object(repo_root, "tree", &payload)
    }
    build_tree(repo_root, "", &entries_by_dir)
}

pub fn write_commit(repo_root: &Path, tree: &str, parent: Option<&str>, author: &str, email: &str, ts: i64, tz: &str, message: &str) -> Result<String> {
    let mut s = String::new();
    s.push_str(&format!("tree {}\n", tree));
    if let Some(p) = parent { s.push_str(&format!("parent {}\n", p)); }
    s.push_str(&format!("author {} <{}> {} {}\n", author, email, ts, tz));
    s.push_str(&format!("committer {} <{}> {} {}\n\n", author, email, ts, tz));
    s.push_str(message);
    write_object(repo_root, "commit", s.as_bytes())
}

pub struct Commit {
    pub tree: String,
    pub parent: Option<String>,
    pub author_name: String,
    pub author_email: String,
    pub message: String,
}

pub fn read_commit(repo_root: &Path, oid: &str) -> Result<Commit> {
    let (typ, data) = read_object(repo_root, oid)?;
    if typ != "commit" { anyhow::bail!("not a commit object"); }
    let text = String::from_utf8(data).context("commit parse")?;
    let mut tree = String::new();
    let mut parent = None;
    let mut author_name = String::new();
    let mut author_email = String::new();
    let mut message = String::new();
    let mut in_msg = false;
    for line in text.lines() {
        if line.is_empty() { in_msg = true; continue; }
        if in_msg { message.push_str(line); message.push('\n'); continue; }
        if let Some(rest) = line.strip_prefix("tree ") { tree = rest.to_string(); continue; }
        if let Some(rest) = line.strip_prefix("parent ") { parent = Some(rest.to_string()); continue; }
        if let Some(rest) = line.strip_prefix("author ") { let parts: Vec<&str> = rest.split('<').collect(); author_name = parts[0].trim().to_string(); if parts.len()>1 { let em = parts[1].split('>').next().unwrap_or(""); author_email = em.to_string(); } continue; }
    }
    Ok(Commit { tree, parent, author_name, author_email, message: message.trim_end().to_string() })
}

pub fn apply_tree(repo_root: &Path, tree_oid: &str) -> Result<()> {
    let (_typ, data) = read_object(repo_root, tree_oid)?;
    // naive: clear working directory except .git, then write files from tree (recursively)
    // For brevity, we only support flat trees here; subtrees can be expanded similarly.
    // TODO: recursive apply for subtrees
    for entry in parse_tree_entries(&data) {
        if entry.mode == "40000" { continue; }
        let (_typ, blob) = read_object(repo_root, &entry.oid)?;
        let target = repo_root.join(&entry.path);
        if let Some(parent) = target.parent() { fs::create_dir_all(parent)?; }
        fs::write(target, blob)?;
    }
    Ok(())
}

struct TreeEntry { mode: String, path: String, oid: String }
fn parse_tree_entries(data: &[u8]) -> Vec<TreeEntry> {
    let mut v = Vec::new();
    let mut i = 0usize;
    while i < data.len() {
        // mode SP name NUL oid(20)
        let mut j = i;
        while j < data.len() && data[j] != b' ' { j+=1; }
        let mode = String::from_utf8_lossy(&data[i..j]).to_string();
        j+=1; let k = j;
        while j < data.len() && data[j] != 0 { j+=1; }
        let name = String::from_utf8_lossy(&data[k..j]).to_string();
        j+=1; let oid_bytes = &data[j..j+20];
        let oid = hex(oid_bytes);
        i = j+20;
        v.push(TreeEntry { mode, path: name, oid });
    }
    v
}

fn write_object(repo_root: &Path, typ: &str, payload: &[u8]) -> Result<String> {
    let header = format!("{} {}\0", typ, payload.len());
    let mut hasher = Sha1::new();
    hasher.update(header.as_bytes());
    hasher.update(payload);
    let oid = hasher.finalize();
    let hex_oid = hex(oid.as_slice());
    let dir = git_dir(repo_root).join("objects").join(&hex_oid[0..2]);
    let path = dir.join(&hex_oid[2..]);
    if !path.exists() {
        fs::create_dir_all(&dir)?;
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(header.as_bytes())?;
        enc.write_all(payload)?;
        let compressed = enc.finish()?;
        fs::write(path, compressed)?;
    }
    Ok(hex_oid)
}

pub fn read_object(repo_root: &Path, oid_hex: &str) -> Result<(String, Vec<u8>)> {
    let dir = git_dir(repo_root).join("objects").join(&oid_hex[0..2]);
    let path = dir.join(&oid_hex[2..]);
    let mut dec = ZlibDecoder::new(fs::File::open(path)?);
    let mut buf = Vec::new();
    dec.read_to_end(&mut buf)?;
    // parse header
    let mut i = 0usize;
    while i < buf.len() && buf[i] != b' ' { i+=1; }
    let typ = String::from_utf8(buf[0..i].to_vec())?;
    i+=1; let mut j = i;
    while j < buf.len() && buf[j] != 0 { j+=1; }
    let _len = String::from_utf8(buf[i..j].to_vec())?.parse::<usize>().unwrap_or(0);
    j+=1; let payload = buf[j..].to_vec();
    Ok((typ, payload))
}

pub fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{:02x}", b)).collect::<String>() }
pub fn hex_to_bytes(hexs: &str) -> Vec<u8> { (0..hexs.len()).step_by(2).map(|i| u8::from_str_radix(&hexs[i..i+2], 16).unwrap()).collect() }