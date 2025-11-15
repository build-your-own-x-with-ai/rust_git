use anyhow::{anyhow, Context, Result};
use std::{io::{Read, Write}, path::Path, process::{Command, Stdio}};
use tracing::info;

use crate::{refs as rrefs, objects, pack::{PackBuilder, ObjType}, pktline};

fn parse_remote_url(url: &str) -> Result<(String, String)> {
    // support: git@host:path.git or ssh://user@host/path.git
    if let Some((userhost, path)) = url.split_once(":") { // git@host:path
        let host = userhost.split('@').nth(1).ok_or_else(|| anyhow!("invalid ssh url"))?;
        return Ok((host.to_string(), path.to_string()));
    }
    if url.starts_with("ssh://") {
        let rest = &url[6..];
        let mut parts = rest.splitn(2, '/');
        let host = parts.next().ok_or_else(|| anyhow!("invalid ssh url"))?;
        let path = parts.next().ok_or_else(|| anyhow!("invalid ssh url"))?;
        return Ok((host.to_string(), path.to_string()));
    }
    Err(anyhow!("unsupported remote url: {url}"))
}

fn resolve_remote_url(repo_root: &Path, remote: &str) -> Result<String> {
    if remote.starts_with("ssh://") || remote.contains(":") { return Ok(remote.to_string()); }
    let cfg = repo_root.join(".git/config");
    let s = std::fs::read_to_string(&cfg)?;
    let needle = format!("[remote \"{}\"]", remote);
    if let Some(pos) = s.find(&needle) {
        let rest = &s[pos+needle.len()..];
        for line in rest.lines() { let l = line.trim(); if l.starts_with("url = ") { return Ok(l[6..].trim().to_string()); } if l.starts_with('[') { break; } }
    }
    Err(anyhow!("remote not found: {remote}"))
}

pub fn push_current_branch(repo_root: &str, remote: &str, branch: &str) -> Result<()> {
    let repo = Path::new(repo_root);
    let remote_url = resolve_remote_url(repo, remote)?;
    let head_target = rrefs::resolve_head(repo)?;
    let current_branch = match head_target { rrefs::Head::Reference(r) => r, rrefs::Head::Detached(_) => return Err(anyhow!("HEAD detached")), };
    if current_branch != format!("refs/heads/{}", branch) { return Err(anyhow!("HEAD not on target branch")); }
    let new_oid = rrefs::read_ref(repo, &current_branch).ok_or_else(|| anyhow!("no local tip"))?;

    // Connect to remote receive-pack via SSH
    let (host, repo_path) = parse_remote_url(&remote_url)?;
    info!("Connecting SSH to {host} git-receive-pack {repo_path}");
    let mut child = Command::new("ssh")
        .arg(host)
        .arg(format!("git-receive-pack {}", repo_path))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("ssh spawn failed")?;

    let mut stdout = child.stdout.take().unwrap();
    // Read advertised refs until flush
    let mut adv = Vec::new();
    loop {
        let mut lenbuf = [0u8;4];
        stdout.read_exact(&mut lenbuf).context("read pkt-len")?;
        let len = usize::from_str_radix(std::str::from_utf8(&lenbuf).unwrap_or("0000"), 16).unwrap_or(0);
        if len == 0 { break; }
        let mut payload = vec![0u8; len-4];
        stdout.read_exact(&mut payload)?;
        adv.push(payload);
    }
    // Find remote branch oid (old)
    let mut old_oid = String::from("0000000000000000000000000000000000000000");
    for pl in &adv {
        // format: "<oid> <ref>\0capabilities" for first line, or without caps
        if let Ok(s) = std::str::from_utf8(pl) {
            if let Some((oid, rest)) = s.split_once(' ') {
                if let Some((rname, _cap)) = rest.split_once('\0') { if rname == format!("refs/heads/{}", branch) { old_oid = oid.to_string(); break; } }
                else if rest == format!("refs/heads/{}", branch) { old_oid = oid.to_string(); break; }
            }
        }
    }

    // Build pack: gather reachable objects from new_oid (naive: traverse parents, collect commit/tree/blob from loose store)
    let mut builder = PackBuilder::new();
    let mut to_visit = vec![new_oid.clone()];
    let mut seen = std::collections::HashSet::new();
    while let Some(oid) = to_visit.pop() {
        if !seen.insert(oid.clone()) { continue; }
        let (typ, data) = objects::read_object(repo, &oid)?;
        match typ.as_str() {
            "commit" => {
                builder.add(ObjType::Commit, data.clone());
                // parse tree and parent
                let text = String::from_utf8_lossy(&data);
                for line in text.lines() {
                    if let Some(t) = line.strip_prefix("tree ") { to_visit.push(t.to_string()); }
                    if let Some(p) = line.strip_prefix("parent ") { to_visit.push(p.to_string()); }
                }
            }
            "tree" => {
                builder.add(ObjType::Tree, data.clone());
                // enqueue blobs and subtrees
                let mut i = 0usize;
                while i < data.len() {
                    let mut j = i; while j < data.len() && data[j] != b' ' { j+=1; }
                    j+=1; let mut k = j; while k < data.len() && data[k] != 0 { k+=1; }
                    k+=1; let oidb = &data[k..k+20];
                    let oidhex = objects::hex(oidb);
                    to_visit.push(oidhex);
                    i = k+20;
                }
            }
            "blob" => { builder.add(ObjType::Blob, data.clone()); }
            _ => {}
        }
    }
    let pack = builder.build()?;

    // Send update command + pack
    let mut stdin = child.stdin.take().unwrap();
    let first = format!("{} {} refs/heads/{}\0report-status\n", old_oid, new_oid, branch);
    stdin.write_all(&pktline::encode(first.as_bytes()))?;
    stdin.write_all(&pktline::flush())?;
    stdin.write_all(&pack)?;
    stdin.flush()?;

    // Read status
    let mut resp = Vec::new(); stdout.read_to_end(&mut resp)?;
    let lines = pktline::decode_stream(&resp);
    let mut ok = false;
    for l in lines {
        if let Ok(s) = std::str::from_utf8(&l) { if s.contains("unpack ok") || s.contains(&format!("ok refs/heads/{}", branch)) { ok = true; } }
    }
    if !ok { return Err(anyhow!("push failed (no ok in response)")); }
    info!("Push completed");
    Ok(())
}