use anyhow::Result;
use std::{fs, path::{Path, PathBuf}};

fn git_dir(repo_root: &Path) -> PathBuf { repo_root.join(".git") }

pub enum Head {
    Reference(String),
    Detached(String),
}

pub fn resolve_head(repo_root: &Path) -> Result<Head> {
    let head = fs::read_to_string(git_dir(repo_root).join("HEAD"))?;
    if let Some(r) = head.strip_prefix("ref: ") { Ok(Head::Reference(r.trim().to_string())) } else { Ok(Head::Detached(head.trim().to_string())) }
}

pub fn set_head_ref(repo_root: &Path, r: &str) -> Result<()> { fs::write(git_dir(repo_root).join("HEAD"), format!("ref: {}\n", r))?; Ok(()) }

pub fn read_ref(repo_root: &Path, r: &str) -> Option<String> {
    let p = git_dir(repo_root).join(r);
    fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

pub fn update_ref(repo_root: &Path, r: &str, oid: &str) -> Result<()> {
    let p = git_dir(repo_root).join(r);
    if let Some(parent) = p.parent() { fs::create_dir_all(parent)?; }
    fs::write(p, format!("{}\n", oid))?;
    Ok(())
}