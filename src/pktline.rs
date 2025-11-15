pub fn encode(payload: &[u8]) -> Vec<u8> {
    let len = payload.len() + 4;
    let mut v = format!("{:04x}", len).into_bytes();
    v.extend_from_slice(payload);
    v
}

pub fn flush() -> Vec<u8> { b"0000".to_vec() }

pub fn decode_stream(buf: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 4 <= buf.len() {
        let len = usize::from_str_radix(std::str::from_utf8(&buf[i..i+4]).unwrap_or("0000"), 16).unwrap_or(0);
        if len == 0 { out.push(Vec::new()); i += 4; continue; }
        let end = i + len;
        if end > buf.len() { break; }
        out.push(buf[i+4..end].to_vec());
        i = end;
    }
    out
}