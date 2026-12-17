//! Archicad 27 ROF FDB containers. All offsets are relative to a checked
//! block. Never follow references outside the file or execute library code.
//! Format notes: https://www.innerscene.com/tools/pln-file-format
//! QuickLZ level 1: https://github.com/ReSpeak/quicklz/blob/master/Format.md

use super::{Result, require};
use crate::progress::Progress;
use std::collections::{HashMap, HashSet};

pub(super) type Id = u128;

// Binary fields are little endian. Treat ids as opaque byte strings.
#[derive(Clone, Copy)]
pub(super) struct Data<'a>(pub &'a [u8]);
impl<'a> Data<'a> {
    pub fn bytes(self, i: usize, n: usize) -> Result<&'a [u8]> {
        self.0.get(i..i.saturating_add(n)).ok_or_else(|| "truncated block".into())
    }
    fn array<const N: usize>(self, i: usize) -> Result<[u8; N]> {
        self.bytes(i, N)?.try_into().map_err(|_| "truncated field".into())
    }
    pub fn id(self, i: usize) -> Result<Id> {
        Ok(Id::from_be_bytes(self.array(i)?))
    }
    pub fn byte(self, i: usize) -> Result<usize> {
        Ok(self.array::<1>(i)?[0] as usize)
    }
    pub fn short(self, i: usize) -> Result<usize> {
        Ok(u16::from_le_bytes(self.array(i)?) as usize)
    }
    pub fn int(self, i: usize) -> Result<usize> {
        Ok(u32::from_le_bytes(self.array(i)?) as usize)
    }
    fn long(self, i: usize) -> Result<usize> {
        usize::try_from(u64::from_le_bytes(self.array(i)?)).map_err(|_| "invalid offset".into())
    }
    pub fn real(self, i: usize) -> Result<f64> {
        Ok(f64::from_le_bytes(self.array(i)?))
    }
    pub fn number(self, i: usize) -> Result<f64> {
        let x = self.real(i)?;
        require(x.abs() < 1e5, "coordinate")?;
        Ok(x)
    }
    pub fn mm(self, i: usize) -> Result<f64> {
        Ok(super::round(self.number(i)? * 1000.))
    }
    pub fn point<const N: usize>(self, i: usize) -> Result<[f64; N]> {
        let mut p = [0.; N];
        for (j, x) in p.iter_mut().enumerate() {
            *x = self.mm(i + j * 8)?;
        }
        Ok(p)
    }
    pub fn text(self, i: usize) -> Result<String> {
        let n = self.int(i)?;
        require(n <= 65536, "string length")?;
        let words: Vec<_> = self.bytes(i + 4, 2 * n)?.as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
        String::from_utf16(&words).map_err(|_| "invalid UTF-16".into())
    }
    fn block(self, i: usize) -> Result<Data<'a>> {
        require(self.bytes(i, 2)? == b"BL", "block header")?;
        let len = self.int(i + 2)?.checked_mul(16).ok_or("block extent")?;
        require(len > 0, "empty block")?;
        Ok(Data(self.bytes(i, len)?))
    }
}

// Decode one independent QuickLZ chunk. References can overlap the output.
fn quicklz(src: Data<'_>, limit: usize, out: &mut Vec<u8>) -> Result<usize> {
    let flag = src.byte(0)?;
    let (packed, size, mut pos) = if flag & 2 == 0 { (src.byte(1)?, src.byte(2)?, 3) } else { (src.int(1)?, src.int(5)?, 9) };
    require(flag & 0xfc == 0x44 && packed >= pos && (1..=limit).contains(&size), "QuickLZ header")?;
    let src = Data(src.bytes(0, packed)?);
    if flag & 1 == 0 {
        require(packed == size + pos, "literal length")?;
        out.extend_from_slice(src.bytes(pos, size)?);
        return Ok(packed);
    }
    let mut last = [usize::MAX; 4096];
    let mut cursor = out.len();
    let end = cursor + size;
    let mut control = 1;
    while out.len() < end {
        if control == 1 {
            control = src.int(pos)?;
            require(control >> 31 == 1, "QuickLZ control")?;
            pos += 4;
        }
        let start = out.len();
        let copy = control & 1 != 0;
        control >>= 1;
        if copy {
            let token = src.short(pos)?;
            pos += 2;
            let mut n = (token & 15) + 2;
            if n == 2 {
                n = src.byte(pos)?;
                pos += 1;
            }
            let base = last[token >> 4];
            require(base < start && (3..=end - start).contains(&n), "QuickLZ reference")?;
            for i in base..base + n {
                out.push(out[i]);
            }
        } else {
            out.push(src.byte(pos)? as u8);
            pos += 1;
        }
        let stop = if copy { start + 1 } else { start.saturating_sub(1) };
        while cursor < stop {
            let w = out[cursor] as usize | (out[cursor + 1] as usize) << 8 | (out[cursor + 2] as usize) << 16;
            last[(w ^ (w >> 12)) & 4095] = cursor;
            cursor += 1;
        }
        if copy {
            cursor = out.len();
        }
    }
    require(pos == packed, "QuickLZ length")?;
    Ok(pos)
}

fn group(x: Data<'_>, remaining: &mut usize) -> Result<Vec<u8>> {
    require(x.id(0)? == 0x79a8a99645b44af3983833c33a061b06, "group signature")?;
    let (size, count) = (x.long(16)?, x.long(24)?);
    require((1..=64 << 20).contains(&size) && (1..=256).contains(&count) && size <= *remaining, "group size")?;
    *remaining -= size;
    let mut out = Vec::with_capacity(size);
    let mut pos = 32;
    for _ in 0..count {
        let n = x.int(pos)?;
        pos += 4;
        let used = quicklz(Data(x.bytes(pos, n)?), (size - out.len()).min(1 << 20), &mut out)?;
        require(used == n, "group chunk")?;
        pos += n;
    }
    require(out.len() == size && pos + 2 + x.short(pos)? == x.0.len(), "group trailer")?;
    Ok(out)
}

fn payload(x: Data<'_>, remaining: &mut usize) -> Result<Vec<u8>> {
    let kind = x.byte(10)?;
    let (len, start) = if x.byte(9)? & 15 < 7 { (x.short(27)?, 29) } else { (x.int(27)?, 31) };
    let (size, at) = if kind == 132 { (len, start + 4) } else { (x.int(start)?, start + 8) };
    require(size <= 64 << 20 && size <= *remaining, "payload limit")?;
    *remaining -= size;
    let src = x.bytes(at, len)?;
    let mut out = Vec::with_capacity(size);
    match kind {
        132 => out.extend_from_slice(src),
        133 => {
            let mut input = src.iter().copied();
            while let Some(mask) = input.next() {
                require(out.len() < size, "trailing mask")?;
                for bit in 0..8.min(size - out.len()) {
                    out.push(if mask & (1 << bit) != 0 { input.next().ok_or("short mask")? } else { 0 });
                }
            }
        }
        134 => {
            let mut pos = 0;
            while pos < len {
                pos += quicklz(Data(&src[pos..]), (size - out.len()).min(1 << 18), &mut out)?;
            }
        }
        _ => return Err(format!("unsupported encoding {kind}")),
    }
    require(out.len() == size, "payload length")?;
    Ok(out)
}

fn role(id: Id) -> Option<&'static str> {
    Some(match id {
        0xe02affd5ddebb549a850b5cfe9e0b438 => "surface",
        0x9b5e0c2b5e608f4baaaecc166f03bee5 => "building",
        0x057dc524136d20458ffae7542785ab12 => "photo",
        0x7d22db11e4dbaf4588b66fddea993f71 => "params",
        0xc3ceefdbbf1b6748b8b3c4f7c859df61 => "object",
        0xaf5e42b03c166c41b030050e538b85e0 => "tread",
        0x81aed3bfc0d25f4dbadaa005458c7c3e => "riser",
        0x9db37a3173e252488ab31223970e418f => "stair-member",
        0xf1312736815df449b6a196fb6801128b => "stair-plate",
        0xbe1d4f9e62936f459b2f6abb72028bbc => "marker",
        0x3da3fc2b38bde349bf6d52ac8b850b9f => "part",
        0xdd231e04ca9f534a96338865f82a3a40 => "master",
        0x3cafac32b8269345926cf81a205550ba => "layout",
        0x4d243b8ca4a5d645b917ce005c1c6161 => "drawref",
        0x528cbe2db393b546a0a92492c45c2ab3 => "drawing",
        0xae7ec0e62a5a974595a973e7543ac91e => "note",
        0x737dfebd781cca4a809b1b25747e3126 => "line",
        0x228bdcb06dadf14b97335077b6588fc4 => "border",
        0x8245654faf33524eabfcc35d46765ec4 => "wall",
        0x0d9d7c5f4ba84042a67df1458abafd0e => "foot",
        0xff774432267a534da38e8f39f678c2b8 => "vertical",
        0xa061f1934e4cf74da1004fd0e8c4f1e1 => "window",
        0x8976f0d8fa9cbe4faeb40a60b8e667ee => "door",
        0x75125c944879d44187449d22d72ca486 => "floor",
        0x85ebe813335aa347a4d41e05296aec7e => "column",
        0xab821a7acd69e640a7d876564f981cf9 => "colseg",
        0x551919c4c687b64fb0745f094fe9f6a6 => "profile",
        0x85d2c2a57c5a684a95549eda9d4556ca => "beam",
        0xc67babcb3ae033419161c28ed3368672 => "beamseg",
        0x256b04bcd6271a46a6e56fa0e8594a95 => "database",
        0xcbb8a72f33eed6488daa8a3fe02bddea => "storeys",
        0xd3858d46688b6d48903456beaad7ad95 => "bounds",
        0x67acb6252b597048912d3fd0d55006c9 => "story",
        0x7b3c36e60e94eb4daf958b3b39e86bd2 => "morph",
        0xad8c58f158255c49820bf3bcf4651007 => "body",
        0x157f0ffab429054980fac6769109847b => "stair",
        0x21764c9de9512345a3baf2121777bcbe => "roof",
        _ => return None,
    })
}

pub(super) struct Records {
    objects: HashMap<Id, (&'static str, Vec<u8>)>,
    groups: HashMap<&'static str, Vec<Id>>,
}
impl Records {
    pub fn ids(&self, kind: &str) -> &[Id] {
        self.groups.get(kind).map_or(&[], Vec::as_slice)
    }
    pub fn get(&self, id: Id) -> Data<'_> {
        Data(&self.objects[&id].1)
    }
    pub fn many(&self, v: Data<'_>, kind: &str) -> Vec<Id> {
        // Preserve the order of the links in the owner, ignoring repeated ids.
        let mut seen = HashSet::new();
        if self.ids(kind).is_empty() {
            return Vec::new();
        }
        v.0.windows(16)
            .filter_map(|s| {
                let id = Id::from_be_bytes(s.try_into().ok()?);
                (self.objects.get(&id)?.0 == kind && seen.insert(id)).then_some(id)
            })
            .collect()
    }
    pub fn link(&self, v: Data<'_>, kind: &str) -> Result<Id> {
        match self.many(v, kind).as_slice() {
            [id] => Ok(*id),
            _ => Err(format!("ambiguous or missing {kind} link")),
        }
    }
    pub fn one(&self, v: Data<'_>, kind: &str) -> Result<Data<'_>> {
        Ok(self.get(self.link(v, kind)?))
    }
}

pub(super) fn decode(b: Data<'_>, progress: &Progress) -> Result<Records> {
    require(b.0.starts_with(b"ROF FDB ") && b.short(38)? == 65000, "expected an Archicad ROF FDB project")?;
    let base = b.int(63)?.checked_mul(16).and_then(|n| n.checked_add(32)).ok_or("root extent")?;
    require(base > 32 && base < b.0.len(), "root extent")?;
    let mut root = None;
    let mut classes = None;
    let mut pos = 32;
    while pos < base {
        let x = b.block(pos)?;
        pos += x.0.len();
        require(pos <= base, "root block length")?;
        match x.short(6)? {
            65001 => {
                require(classes.is_none(), "duplicate class table")?;
                classes = Some(Data(x.bytes(31, x.int(27)?)?));
            }
            65003 => {
                let len = x.int(27)?;
                require(root.is_none() && len >= 40 && (len - 40) % 30 == 0, "directory size")?;
                root = Some(x.bytes(71, len - 40)?);
            }
            _ => {}
        }
    }
    let classes = classes.ok_or("missing class table")?;
    let mut rows = Vec::new();
    for row in root.ok_or("missing directory")?.as_chunks::<30>().0 {
        let row = Data(row);
        let tag = row.short(0)?;
        let units = row.int(10)?;
        if units == 0 {
            require(tag == 65502, "directory row")?;
            continue;
        }
        let start = row.long(2)?;
        require(start <= b.0.len() / 16 && units <= b.0.len() / 16, "allocation extent")?;
        let i = base + start * 16;
        let end = i + units * 16;
        require(end <= b.0.len(), "allocation outside file")?;
        if tag != 65400 {
            let x = b.block(i)?;
            require(x.short(6)? == tag && x.0.len() == end - i && x.id(11)? == row.id(14)?, "allocation mismatch")?;
        }
        rows.push((i, end, tag));
    }
    rows.sort_unstable();
    let mut remaining = 256 << 20;
    let mut expanded = 256 << 20;
    let mut seen = HashSet::new();
    let mut db = Records { objects: HashMap::new(), groups: HashMap::new() };
    progress.stage("Reading elements", rows.len() as u64);
    for (i, end, tag) in rows {
        progress.check()?;
        require(i >= pos, "overlapping allocations")?;
        pos = end;
        let mut x = Data(&b.0[i..end]);
        let buf;
        if tag == 65400 {
            buf = group(x, &mut expanded)?;
            x = Data(&buf);
        }
        while !x.0.is_empty() {
            let raw = x.block(0)?;
            x = Data(&x.0[raw.0.len()..]);
            let ty = raw.short(6)?;
            if ty == 65500 {
                continue;
            }
            let guid = raw.id(11)?;
            require(seen.len() < 1_000_000 && seen.insert(guid), "invalid or duplicate object id")?;
            let data = payload(raw, &mut remaining)?;
            let class = classes.id(ty * 16)?;
            require(Data(&data).id(0)? == class, "class mismatch")?;
            if let Some(kind) = role(class) {
                db.groups.entry(kind).or_default().push(guid);
                db.objects.insert(guid, (kind, data));
            }
        }
        progress.step(1);
    }
    Ok(db)
}
