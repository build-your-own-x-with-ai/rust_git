use anyhow::{anyhow, Result};
use chrono::Local;
use std::{fs, io::Write, path::{Path, PathBuf}};
use std::os::unix::fs::PermissionsExt;
use tracing::info;

use crate::{objects, refs as rrefs, index as rindex};

fn git_dir(repo_root: &str) -> PathBuf { Path::new(repo_root).join(".git") }

pub fn init(path: &str) -> Result<()> {
    let git = git_dir(path);
    fs::create_dir_all(git.join("objects"))?;
    fs::create_dir_all(git.join("refs/heads"))?;
    fs::write(git.join("HEAD"), b"ref: refs/heads/main\n")?;
    info!("Initialized empty Git repository with HEAD on main");
    Ok(())
}

pub fn add(path: &str, file: &str) -> Result<()> {
    let repo = Path::new(path);
    let full = repo.join(file);
    let oid = objects::write_blob(repo, &full)?;
    let mode = if is_executable(&full)? { "100755" } else { "100644" };
    let mut idx = rindex::load(repo)?;
    idx.upsert(file, mode, &oid)?;
    idx.save(repo)?;
    info!("Staged {file}");
    Ok(())
}

pub fn commit(path: &str, message: &str) -> Result<()> {
    let repo = Path::new(path);
    let idx = rindex::load(repo)?;
    let tree_oid = objects::write_tree_from_index(repo, &idx)?;

    let name = std::env::var("GIT_AUTHOR_NAME").or_else(|_| std::env::var("USER")).unwrap_or_else(|_| "rgit".to_string());
    let email = std::env::var("GIT_AUTHOR_EMAIL").unwrap_or_else(|_| "rgit@example.com".to_string());
    let now = Local::now();
    let ts = now.timestamp();
    let tz = "+0000";

    let head_target = rrefs::resolve_head(repo)?;
    let current_branch = match &head_target { rrefs::Head::Reference(r) => r.clone(), rrefs::Head::Detached(_) => return Err(anyhow!("HEAD detached")), };
    let parent = rrefs::read_ref(repo, &current_branch);
    let commit_oid = objects::write_commit(repo, &tree_oid, parent.as_deref(), &name, &email, ts, tz, message)?;
    rrefs::update_ref(repo, &current_branch, &commit_oid)?;
    info!("Created commit {commit_oid}");
    Ok(())
}

pub fn status(path: &str) -> Result<()> {
    let repo = Path::new(path);
    let idx = rindex::load(repo)?;
    // List working dir files (non-hidden, skip .git)
    let mut seen = std::collections::HashSet::new();
    for entry in walkdir::WalkDir::new(repo).into_iter().filter_map(|e| e.ok()) {
        let p = entry.path();
        if p.is_dir() { continue; }
        if p.strip_prefix(repo).ok().map(|rp| rp.starts_with(".git")).unwrap_or(false) { continue; }
        let rel = p.strip_prefix(repo).unwrap().to_string_lossy().to_string();
        seen.insert(rel.clone());
        match idx.get(&rel) {
            Some(item) => {
                let oid = objects::hash_blob_bytes(&fs::read(p)?);
                if oid != item.oid { println!(" M {}", rel); }
            }
            None => println!("?? {}", rel),
        }
    }
    for (path, _item) in idx.entries.iter() {
        if !seen.contains(path) { println!(" D {}", path); }
    }
    Ok(())
}

pub fn log(path: &str) -> Result<()> {
    let repo = Path::new(path);
    let head_target = rrefs::resolve_head(repo)?;
    let start_oid = match head_target { rrefs::Head::Reference(r) => rrefs::read_ref(repo, &r).ok_or_else(|| anyhow!("no HEAD target"))?, rrefs::Head::Detached(oid) => oid };
    let mut current = Some(start_oid);
    while let Some(oid) = current {
        let commit = objects::read_commit(repo, &oid)?;
        println!("commit {}", oid);
        println!("Author: {} <{}>", commit.author_name, commit.author_email);
        println!("    {}\n", commit.message);
        current = commit.parent;
    }
    Ok(())
}

pub fn branch(path: &str, name: &str) -> Result<()> {
    let repo = Path::new(path);
    let head_target = rrefs::resolve_head(repo)?;
    let tip = match head_target { rrefs::Head::Reference(r) => rrefs::read_ref(repo, &r), rrefs::Head::Detached(oid) => Some(oid) };
    if let Some(oid) = tip { rrefs::update_ref(repo, &format!("refs/heads/{}", name), &oid)?; }
    info!("Created branch {name}");
    Ok(())
}

pub fn checkout(path: &str, name: &str) -> Result<()> {
    let repo = Path::new(path);
    let target = rrefs::read_ref(repo, &format!("refs/heads/{}", name)).ok_or_else(|| anyhow!("branch not found"))?;
    // Update HEAD symbolic ref
    rrefs::set_head_ref(repo, &format!("refs/heads/{}", name))?;
    // Apply tree to working directory
    let commit = objects::read_commit(repo, &target)?;
    objects::apply_tree(repo, &commit.tree)?;
    info!("Checked out {name}");
    Ok(())
}

pub fn remote_add(path: &str, name: &str, url: &str) -> Result<()> {
    let cfg = git_dir(path).join("config");
    let mut s = String::new();
    if cfg.exists() { s = fs::read_to_string(&cfg)?; }
    if s.contains(&format!("[remote \"{}\"]", name)) { return Err(anyhow!("remote {name} already exists")); }
    let mut f = fs::OpenOptions::new().create(true).append(true).open(&cfg)?;
    writeln!(f, "[remote \"{}\"]\n    url = {}\n", name, url)?;
    info!("Added remote {name} -> {url}");
    Ok(())
}

fn is_executable(p: &Path) -> Result<bool> {
    Ok(fs::metadata(p)?.permissions().mode() & 0o111 != 0)
}