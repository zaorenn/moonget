//! Looking into a zip without unpacking it (and into what is one: docx, 3mf, epub, jar). Only the
//! list at the end of the file is read, so an archive of any size opens at once.

use std::fs::File;
use std::io::{self, ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub size: u64,
    pub dir: bool,
    packed: u64,
    method: u16,
    secret: bool,
    at: u64,
}

pub struct Zip {
    file: File,
    pub entries: Vec<Entry>,
}

fn n16(b: &[u8], i: usize) -> u64 {
    b.get(i..i + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]) as u64)
}
fn n32(b: &[u8], i: usize) -> u64 {
    b.get(i..i + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as u64)
}
fn n64(b: &[u8], i: usize) -> u64 {
    n32(b, i) | n32(b, i + 4) << 32
}
fn bad() -> io::Error {
    ErrorKind::InvalidData.into()
}

impl Zip {
    pub fn open(path: &Path) -> io::Result<Zip> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        let tail = len.min(65_557 + 20);
        let mut b = vec![0; tail as usize];
        file.seek(SeekFrom::Start(len - tail))?;
        file.read_exact(&mut b)?;
        let end = b.windows(4).rposition(|w| w == b"PK\x05\x06").ok_or_else(bad)?;
        let (mut size, mut at) = (n32(&b, end + 12), n32(&b, end + 16));
        // past 4 GB or 65,535 files the real numbers are in a record of their own
        if end >= 20 && b[end - 20..].starts_with(b"PK\x06\x07") {
            let mut r = [0; 56];
            file.seek(SeekFrom::Start(n64(&b, end - 20 + 8)))?;
            file.read_exact(&mut r)?;
            if r.starts_with(b"PK\x06\x06") {
                (size, at) = (n64(&r, 40), n64(&r, 48));
            }
        }
        if size > 256 << 20 || at.checked_add(size).is_none_or(|e| e > len) {
            return Err(bad());
        }
        let mut b = vec![0; size as usize];
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut b)?;
        let mut entries = Vec::new();
        let mut i = 0;
        while i + 46 <= b.len() && b[i..].starts_with(b"PK\x01\x02") {
            let (name, extra, note) = (n16(&b, i + 28) as usize, n16(&b, i + 30) as usize, n16(&b, i + 32) as usize);
            let Some(raw) = b.get(i + 46..i + 46 + name) else { break };
            let name_s = String::from_utf8_lossy(raw).replace('\\', "/");
            let mut e = Entry { dir: name_s.ends_with('/'), name: name_s, size: n32(&b, i + 24), packed: n32(&b, i + 20), method: n16(&b, i + 10) as u16, secret: n16(&b, i + 8) & 1 != 0, at: n32(&b, i + 42) };
            let mut x = b.get(i + 46 + name..i + 46 + name + extra).unwrap_or(&[]);
            while x.len() >= 4 {
                let n = n16(x, 2) as usize;
                if n16(x, 0) == 1 {
                    let mut k = 4;
                    for v in [&mut e.size, &mut e.packed, &mut e.at] {
                        if *v == 0xFFFF_FFFF && k + 8 <= 4 + n {
                            *v = n64(x, k);
                            k += 8;
                        }
                    }
                }
                x = x.get(4 + n..).unwrap_or(&[]);
            }
            entries.push(e);
            i += 46 + name + extra + note;
        }
        Ok(Zip { file, entries })
    }

    /// One file out of it, if it is no larger than `most`: a small archive can claim to unpack to
    /// more than there is memory for.
    pub fn read(&mut self, name: &str, most: usize) -> io::Result<Vec<u8>> {
        let want = name.trim_start_matches('/');
        let e = self.entries.iter().find(|e| e.name.eq_ignore_ascii_case(want)).ok_or(ErrorKind::NotFound)?.clone();
        if e.secret || e.size > most as u64 || e.packed > most as u64 {
            return Err(ErrorKind::Unsupported.into());
        }
        let mut h = [0; 30];
        self.file.seek(SeekFrom::Start(e.at))?;
        self.file.read_exact(&mut h)?;
        if !h.starts_with(b"PK\x03\x04") {
            return Err(bad());
        }
        self.file.seek(SeekFrom::Current((n16(&h, 26) + n16(&h, 28)) as i64))?;
        let mut b = vec![0; e.packed as usize];
        self.file.read_exact(&mut b)?;
        match e.method {
            0 => Ok(b),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(&b, e.size as usize).map_err(|_| bad()),
            _ => Err(ErrorKind::Unsupported.into()),
        }
    }
}
