// Builds a `.ttc` collection from single fonts for tests (the fonts are
// unmodified: each is copied whole, and only its table offsets, which in a
// collection count from the start of the file, are moved). Included with
// `include!` by `patter-font`'s and `patter`'s tests.

#[allow(dead_code)]
fn make_ttc(fonts: &[&[u8]]) -> Vec<u8> {
    let be32 = |d: &[u8], o: usize| u32::from_be_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]);
    let mut out = Vec::new();
    out.extend_from_slice(b"ttcf");
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&(fonts.len() as u32).to_be_bytes());
    let header = 12 + 4 * fonts.len();
    let mut base = header;
    let mut bodies = Vec::new();
    for f in fonts {
        out.extend_from_slice(&(base as u32).to_be_bytes());
        let mut body = f.to_vec();
        let tables = u16::from_be_bytes([f[4], f[5]]) as usize;
        for i in 0..tables {
            let rec = 12 + 16 * i + 8;
            let moved = be32(f, rec) + base as u32;
            body[rec..rec + 4].copy_from_slice(&moved.to_be_bytes());
        }
        base += body.len().next_multiple_of(4);
        bodies.push(body);
    }
    for mut b in bodies {
        b.resize(b.len().next_multiple_of(4), 0);
        out.extend_from_slice(&b);
    }
    out
}
