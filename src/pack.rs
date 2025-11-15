use anyhow::Result;
use flate2::{write::ZlibEncoder, Compression};
use sha1::{Digest, Sha1};
use std::io::Write;

pub enum ObjType { Commit = 1, Tree = 2, Blob = 3 }

fn varint_type_size(typ: ObjType, size: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut s = size;
    let first = ((typ as u8) << 4) | ((s & 0x0f) as u8);
    s >>= 4;
    if s == 0 { out.push(first); } else { out.push(first | 0x80); while s > 0 { let b = (s & 0x7f) as u8; s >>= 7; out.push(if s>0 { b | 0x80 } else { b }); } }
    out
}

pub struct PackBuilder { entries: Vec<(ObjType, Vec<u8>)> }

impl PackBuilder {
    pub fn new() -> Self { Self { entries: Vec::new() } }
    pub fn add(&mut self, typ: ObjType, payload: Vec<u8>) { self.entries.push((typ, payload)); }
    pub fn build(self) -> Result<Vec<u8>> {
        let mut buf = Vec::new();
        buf.extend_from_slice(b"PACK");
        buf.extend_from_slice(&2u32.to_be_bytes());
        buf.extend_from_slice(&(self.entries.len() as u32).to_be_bytes());
        for (typ, payload) in self.entries {
            let hdr = varint_type_size(typ, payload.len());
            buf.extend_from_slice(&hdr);
            let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
            enc.write_all(&payload)?;
            let compressed = enc.finish()?;
            buf.extend_from_slice(&compressed);
        }
        let mut hasher = Sha1::new();
        hasher.update(&buf);
        let sum = hasher.finalize();
        buf.extend_from_slice(&sum);
        Ok(buf)
    }
}