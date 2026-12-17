//! 3D models drawn without a graphics card: read from STL, OBJ, PLY, OFF, glTF/GLB and 3MF, and
//! painted on every processor core at once, under the same light as the windows. Every triangle of
//! the file is drawn, and nothing runs between two pictures.

use crate::theme::Color;
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

type P3 = [f32; 3];

#[derive(Default, Clone, Debug)]
pub struct Mesh {
    /// Around the middle, scaled so that the whole model fits a ball of radius 1, y upwards.
    pub points: Vec<P3>,
    pub faces: Vec<[u32; 3]>,
    normals: Vec<P3>,
    /// Width, height and depth as the file has them.
    pub size: P3,
}

/// A file larger than this is not opened for a picture of it.
pub const MOST: u64 = 768 << 20;
pub const KINDS: &[&str] = &["stl", "obj", "ply", "off", "glb", "gltf", "3mf"];

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: P3, b: P3) -> P3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn dot(a: P3, b: P3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(a: P3) -> P3 {
    let l = dot(a, a).sqrt().max(1e-20);
    [a[0] / l, a[1] / l, a[2] / l]
}

/* ---- reading ---- */

pub fn load(path: &Path) -> Option<Mesh> {
    if std::fs::metadata(path).ok()?.len() > MOST {
        return None;
    }
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    if ext == "3mf" {
        return finish(read_3mf(path)?, true);
    }
    let b = std::fs::read(path).ok()?;
    match ext.as_str() {
        "stl" => finish(read_stl(&b), true),
        "obj" => finish(read_obj(&b), false),
        "ply" => finish(read_ply(&b)?, false),
        "off" => finish(read_off(&b)?, false),
        "glb" | "gltf" => finish(read_gltf(&b, path.parent()?)?, false),
        _ => None,
    }
}

type Raw = (Vec<P3>, Vec<[u32; 3]>);

/// Puts the model in the middle at a known size and works out which way each corner faces.
fn finish((mut points, mut faces): Raw, z_up: bool) -> Option<Mesh> {
    let n = points.len() as u32;
    faces.retain(|f| f.iter().all(|i| *i < n && points[*i as usize].iter().all(|v| v.is_finite())) && f[0] != f[1] && f[1] != f[2] && f[0] != f[2]);
    if faces.is_empty() {
        return None;
    }
    if z_up {
        // printers count upwards in z, screens in y
        points.iter_mut().for_each(|p| *p = [p[0], p[2], -p[1]]);
    }
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for p in faces.iter().flatten().map(|i| points[*i as usize]) {
        for a in 0..3 {
            lo[a] = lo[a].min(p[a]);
            hi[a] = hi[a].max(p[a]);
        }
    }
    let mid = [0, 1, 2].map(|a| lo[a] + (hi[a] - lo[a]) / 2.);
    let far = faces.iter().flatten().map(|i| { let d = sub(points[*i as usize], mid); dot(d, d) }).fold(0f32, f32::max).sqrt().max(1e-20);
    points.iter_mut().for_each(|p| *p = sub(*p, mid).map(|v| v / far));
    let mut normals = vec![[0f32; 3]; points.len()];
    for f in &faces {
        let [a, b, c] = f.map(|i| points[i as usize]);
        let n = cross(sub(b, a), sub(c, a));
        for i in f {
            let m = &mut normals[*i as usize];
            *m = [m[0] + n[0], m[1] + n[1], m[2] + n[2]];
        }
    }
    normals.iter_mut().for_each(|n| *n = unit(*n));
    Some(Mesh { points, faces, normals, size: sub(hi, lo) })
}

fn f32le(b: &[u8], i: usize) -> f32 {
    f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// An STL says every corner again for each triangle; corners in the same place become one, so a
/// round surface can be shaded round.
struct Weld {
    at: HashMap<[u32; 3], u32, std::hash::BuildHasherDefault<Quick>>,
    points: Vec<P3>,
}
#[derive(Default)]
struct Quick(u64);
impl std::hash::Hasher for Quick {
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 29
    }
    fn write(&mut self, b: &[u8]) {
        for c in b.chunks(8) {
            let mut w = [0; 8];
            w[..c.len()].copy_from_slice(c);
            self.write_u64(u64::from_le_bytes(w));
        }
    }
    fn write_u32(&mut self, n: u32) {
        self.write_u64(n as u64);
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(23) ^ n).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
    fn write_usize(&mut self, _: usize) {}
}
impl Weld {
    fn new(n: usize) -> Weld {
        Weld { at: HashMap::with_capacity_and_hasher(n, Default::default()), points: Vec::with_capacity(n) }
    }
    fn add(&mut self, p: P3) -> u32 {
        let next = self.points.len() as u32;
        // -0 and 0 are the same place
        let i = *self.at.entry(p.map(|v| (v + 0.).to_bits())).or_insert(next);
        if i == next {
            self.points.push(p);
        }
        i
    }
}

fn read_stl(b: &[u8]) -> Raw {
    let count = if b.len() >= 84 { u32::from_le_bytes([b[80], b[81], b[82], b[83]]) as usize } else { 0 };
    let binary = count > 0 && count.checked_mul(50).is_some_and(|n| 84 + n <= b.len()) && !(b.starts_with(b"solid") && 84 + count * 50 != b.len() && b.windows(6).take(2000).any(|w| w == b"facet "));
    if binary {
        let mut w = Weld::new(count / 2 + 3);
        let faces = (0..count).map(|i| [0, 1, 2].map(|k| { let o = 96 + i * 50 + k * 12; w.add([f32le(b, o), f32le(b, o + 4), f32le(b, o + 8)]) })).collect();
        return (w.points, faces);
    }
    let mut w = Weld::new(1024);
    let mut faces = Vec::new();
    let mut corner = Vec::with_capacity(3);
    for l in lines(b) {
        if let Some(r) = l.strip_prefix("vertex") {
            let Some(p) = three(r) else { continue };
            corner.push(w.add(p));
            if let [a, b, c] = corner[..] {
                faces.push([a, b, c]);
                corner.clear();
            }
        }
    }
    (w.points, faces)
}

/// Lines of text, whatever they are written in; one that is not text is empty.
fn lines(b: &[u8]) -> impl Iterator<Item = &str> {
    b.split(|c| *c == b'\n').map(|l| std::str::from_utf8(l).unwrap_or("").trim())
}
fn three(s: &str) -> Option<P3> {
    let mut it = s.split_ascii_whitespace().map(|v| v.parse::<f32>());
    Some([it.next()?.ok()?, it.next()?.ok()?, it.next()?.ok()?])
}
/// A face of any number of corners as triangles around its first one.
fn fan(faces: &mut Vec<[u32; 3]>, c: &[u32]) {
    for k in 1..c.len().saturating_sub(1) {
        faces.push([c[0], c[k], c[k + 1]]);
    }
}

fn read_obj(b: &[u8]) -> Raw {
    let (mut points, mut faces, mut c) = (Vec::new(), Vec::new(), Vec::new());
    for l in lines(b) {
        match l.as_bytes() {
            [b'v', b' ' | b'\t', ..] => points.push(three(&l[1..]).unwrap_or([0.; 3])),
            [b'f', b' ' | b'\t', ..] => {
                c.clear();
                for t in l[1..].split_ascii_whitespace() {
                    let Ok(i) = t.split('/').next().unwrap_or("").parse::<i64>() else { continue };
                    c.push(if i < 0 { points.len() as i64 + i } else { i - 1 } as u32);
                }
                fan(&mut faces, &c);
            }
            _ => {}
        }
    }
    (points, faces)
}

fn read_off(b: &[u8]) -> Option<Raw> {
    let text = String::from_utf8_lossy(b);
    let mut it = text.lines().map(|l| l.split('#').next().unwrap_or("")).flat_map(str::split_ascii_whitespace).peekable();
    if it.peek()?.to_ascii_uppercase().ends_with("OFF") {
        it.next();
    }
    let (n, m): (usize, usize) = (it.next()?.parse().ok()?, it.next()?.parse().ok()?);
    it.next()?;
    if n.saturating_mul(6) > b.len() || m.saturating_mul(2) > b.len() {
        return None;
    }
    // what follows a corner's place on its line is a colour, so lines matter from here
    let mut rows = text.lines().map(|l| l.split('#').next().unwrap_or("").trim()).filter(|l| !l.is_empty()).skip_while(|l| !l.split_ascii_whitespace().next().is_some_and(|w| w.parse::<usize>().is_ok_and(|v| v == n)) ).skip(1);
    let points = rows.by_ref().take(n).map(|l| three(l).unwrap_or([0.; 3])).collect();
    let mut faces = Vec::with_capacity(m);
    for l in rows.take(m) {
        let mut v = l.split_ascii_whitespace().map(|v| v.parse::<u32>().unwrap_or(u32::MAX));
        let k = v.next()? as usize;
        fan(&mut faces, &v.take(k).collect::<Vec<_>>());
    }
    Some((points, faces))
}

fn read_ply(b: &[u8]) -> Option<Raw> {
    let end = b.windows(10).take(64 << 10).position(|w| w == b"end_header")?;
    let start = end + 10 + b[end + 10..].iter().position(|c| *c == b'\n')? + 1;
    let head = std::str::from_utf8(&b[..end]).ok()?;
    #[derive(Clone)]
    struct Prop {
        name: String,
        kind: u8,
        list: Option<u8>,
    }
    // the kinds by their size; 'f' and 'd' are fractions, capitals have a sign
    let kind = |s: &str| Some(match s { "char" | "int8" => b'A', "uchar" | "uint8" => b'a', "short" | "int16" => b'B', "ushort" | "uint16" => b'b', "int" | "int32" => b'C', "uint" | "uint32" => b'c', "float" | "float32" => b'f', "double" | "float64" => b'd', _ => return None });
    let mut elements: Vec<(String, usize, Vec<Prop>)> = Vec::new();
    let mut format = "";
    for l in head.lines() {
        let w: Vec<&str> = l.split_ascii_whitespace().collect();
        match w[..] {
            ["format", f, ..] => format = f,
            ["element", name, n] => elements.push((name.into(), n.parse().ok()?, Vec::new())),
            ["property", "list", n, k, name] => elements.last_mut()?.2.push(Prop { name: name.into(), kind: kind(k)?, list: Some(kind(n)?) }),
            ["property", k, name] => elements.last_mut()?.2.push(Prop { name: name.into(), kind: kind(k)?, list: None }),
            _ => {}
        }
    }
    let (ascii, big) = (format == "ascii", format.contains("big"));
    let mut words = if ascii { std::str::from_utf8(&b[start..]).ok()? } else { "" }.split_ascii_whitespace();
    let mut at = start;
    let mut next = |k: u8| -> Option<f64> {
        if ascii {
            return words.next()?.parse().ok();
        }
        let n = match k { b'A' | b'a' => 1, b'B' | b'b' => 2, b'd' => 8, _ => 4 };
        let mut v = [0u8; 8];
        let s = b.get(at..at + n)?;
        at += n;
        if big { s.iter().rev().zip(&mut v).for_each(|(a, b)| *b = *a) } else { v[..n].copy_from_slice(s) }
        let u = u64::from_le_bytes(v);
        Some(match k { b'A' => u as i8 as f64, b'B' => u as i16 as f64, b'C' => u as i32 as f64, b'f' => f32::from_bits(u as u32) as f64, b'd' => f64::from_bits(u), _ => u as f64 })
    };
    let (mut points, mut faces, mut c) = (Vec::new(), Vec::new(), Vec::new());
    for (name, n, props) in &elements {
        let axis: Vec<Option<usize>> = props.iter().map(|p| ["x", "y", "z"].iter().position(|a| *a == p.name)).collect();
        for _ in 0..*n {
            let mut p = [0f32; 3];
            for (q, ax) in props.iter().zip(&axis) {
                let Some(l) = q.list else {
                    let v = next(q.kind)?;
                    if let Some(a) = ax {
                        p[*a] = v as f32;
                    }
                    continue;
                };
                let k = next(l)? as usize;
                c.clear();
                for _ in 0..k {
                    c.push(next(q.kind)? as u32);
                }
                if name == "face" && q.name.starts_with("vertex_ind") {
                    fan(&mut faces, &c);
                }
            }
            if name == "vertex" {
                points.push(p);
            }
        }
    }
    Some((points, faces))
}

/// A place and a direction in space, 4 by 4, columns first as glTF writes them.
type M4 = [f32; 16];
const SAME: M4 = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.];
fn times(a: &M4, b: &M4) -> M4 {
    std::array::from_fn(|i| (0..4).map(|k| a[k * 4 + i % 4] * b[i / 4 * 4 + k]).sum())
}
fn place(m: &M4, p: P3) -> P3 {
    [0, 1, 2].map(|i| m[i] * p[0] + m[4 + i] * p[1] + m[8 + i] * p[2] + m[12 + i])
}

fn read_gltf(b: &[u8], dir: &Path) -> Option<Raw> {
    let (json, own): (Value, &[u8]) = if b.starts_with(b"glTF") {
        let n = u32::from_le_bytes(b.get(12..16)?.try_into().ok()?) as usize;
        let rest = b.get(20 + n..).unwrap_or(&[]);
        (serde_json::from_slice(b.get(20..20 + n)?).ok()?, rest.get(8..).unwrap_or(&[]))
    } else {
        (crate::shared::parse(b)?, &[])
    };
    let buffers: Vec<std::borrow::Cow<[u8]>> = json["buffers"].as_array()?.iter().map(|x| match x["uri"].as_str() {
        None => own.into(),
        Some(u) if u.starts_with("data:") => u.split_once(',').and_then(|(_, d)| base64(d)).unwrap_or_default().into(),
        // only a file next to the model, never one a path points to elsewhere
        Some(u) if !u.contains(['/', '\\', ':']) => std::fs::read(dir.join(u.replace("%20", " "))).unwrap_or_default().into(),
        Some(_) => Vec::new().into(),
    }).collect();
    // numbers of one list, as fractions or counts
    let list = |i: &Value| -> Option<(Vec<f64>, usize)> {
        let a = &json["accessors"][i.as_u64()? as usize];
        let v = &json["bufferViews"][a["bufferView"].as_u64()? as usize];
        let buf = buffers.get(v["buffer"].as_u64()? as usize)?;
        let wide = match a["type"].as_str()? { "SCALAR" => 1, "VEC2" => 2, "VEC3" => 3, _ => return None };
        let kind = a["componentType"].as_u64()?;
        let each = match kind { 5120 | 5121 => 1, 5122 | 5123 => 2, 5125 | 5126 => 4, _ => return None };
        let start = (v["byteOffset"].as_u64().unwrap_or(0) + a["byteOffset"].as_u64().unwrap_or(0)) as usize;
        let step = v["byteStride"].as_u64().map_or(wide * each, |s| s as usize);
        let count = a["count"].as_u64()? as usize;
        if start.checked_add(count.checked_sub(1)?.checked_mul(step)?)?.checked_add(wide * each)? > buf.len() {
            return None;
        }
        let one = a["normalized"].as_bool() == Some(true);
        let mut out = Vec::with_capacity(count * wide);
        for k in 0..count {
            for w in 0..wide {
                let s = &buf[start + k * step + w * each..][..each];
                out.push(match kind {
                    5126 => f32::from_le_bytes(s.try_into().ok()?) as f64,
                    5125 => u32::from_le_bytes(s.try_into().ok()?) as f64,
                    5123 => u16::from_le_bytes(s.try_into().ok()?) as f64 / if one { 65535. } else { 1. },
                    5122 => i16::from_le_bytes(s.try_into().ok()?) as f64 / if one { 32767. } else { 1. },
                    5121 => s[0] as f64 / if one { 255. } else { 1. },
                    _ => s[0] as i8 as f64 / if one { 127. } else { 1. },
                });
            }
        }
        Some((out, wide))
    };
    let mut raw: Raw = Default::default();
    let mut put = |mesh: usize, m: &M4| {
        for p in json["meshes"][mesh]["primitives"].as_array().into_iter().flatten() {
            let Some((v, 3)) = list(&p["attributes"]["POSITION"]) else { continue };
            let base = raw.0.len() as u32;
            let n = v.len() / 3;
            raw.0.extend(v.chunks(3).map(|c| place(m, [c[0] as f32, c[1] as f32, c[2] as f32])));
            let idx: Vec<u32> = if p["indices"].is_null() { (0..n as u32).collect() } else { list(&p["indices"]).map(|l| l.0.into_iter().map(|i| i as u32).collect()).unwrap_or_default() };
            let at = |i: usize| idx[i].min(n as u32) + base;
            match p["mode"].as_u64().unwrap_or(4) {
                4 => raw.1.extend((0..idx.len() / 3).map(|i| [at(i * 3), at(i * 3 + 1), at(i * 3 + 2)])),
                5 => raw.1.extend((2..idx.len()).map(|i| if i % 2 == 0 { [at(i - 2), at(i - 1), at(i)] } else { [at(i - 1), at(i - 2), at(i)] })),
                6 => raw.1.extend((2..idx.len()).map(|i| [at(0), at(i - 1), at(i)])),
                _ => {}
            }
        }
    };
    let nums = |v: &Value| v.as_array().map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.) as f32).collect::<Vec<_>>()).unwrap_or_default();
    let local = |n: &Value| -> M4 {
        if let Ok(m) = M4::try_from(nums(&n["matrix"])) {
            return m;
        }
        let t = <P3>::try_from(nums(&n["translation"])).unwrap_or([0.; 3]);
        let [x, y, z, w] = <[f32; 4]>::try_from(nums(&n["rotation"])).unwrap_or([0., 0., 0., 1.]);
        let s = <P3>::try_from(nums(&n["scale"])).unwrap_or([1.; 3]);
        [
            (1. - 2. * (y * y + z * z)) * s[0], 2. * (x * y + z * w) * s[0], 2. * (x * z - y * w) * s[0], 0.,
            2. * (x * y - z * w) * s[1], (1. - 2. * (x * x + z * z)) * s[1], 2. * (y * z + x * w) * s[1], 0.,
            2. * (x * z + y * w) * s[2], 2. * (y * z - x * w) * s[2], (1. - 2. * (x * x + y * y)) * s[2], 0.,
            t[0], t[1], t[2], 1.,
        ]
    };
    let nodes = json["nodes"].as_array().cloned().unwrap_or_default();
    let roots = json["scenes"][json["scene"].as_u64().unwrap_or(0) as usize]["nodes"].as_array().cloned().unwrap_or_default();
    let mut todo: Vec<(usize, M4, u32)> = roots.iter().filter_map(|r| Some((r.as_u64()? as usize, SAME, 0))).collect();
    if todo.is_empty() {
        (0..json["meshes"].as_array()?.len()).for_each(|i| put(i, &SAME));
    }
    let mut steps = 0;
    while let Some((i, m, deep)) = todo.pop() {
        steps += 1;
        let Some(n) = nodes.get(i).filter(|_| deep < 64 && steps < 100_000) else { continue };
        let m = times(&m, &local(n));
        if let Some(k) = n["mesh"].as_u64() {
            put(k as usize, &m);
        }
        todo.extend(n["children"].as_array().into_iter().flatten().filter_map(|c| Some((c.as_u64()? as usize, m, deep + 1))));
    }
    Some(raw)
}

fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        let v = match c { b'A'..=b'Z' => c - b'A', b'a'..=b'z' => c - b'a' + 26, b'0'..=b'9' => c - b'0' + 52, b'+' | b'-' => 62, b'/' | b'_' => 63, _ => return None };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

fn read_3mf(path: &Path) -> Option<Raw> {
    #[derive(Default)]
    struct Part {
        points: Vec<P3>,
        faces: Vec<[u32; 3]>,
        parts: Vec<(String, M4)>,
    }
    let mut zip = crate::zip::Zip::open(path).ok()?;
    let files: Vec<String> = zip.entries.iter().filter(|e| e.name.to_lowercase().ends_with(".model")).map(|e| e.name.clone()).collect();
    let mut all: HashMap<String, Part> = HashMap::new();
    let mut build: Vec<(String, M4)> = Vec::new();
    for f in &files {
        let b = zip.read(f, 1 << 30).ok()?;
        let xml = String::from_utf8_lossy(&b);
        let key = |p: Option<&str>, id: &str| format!("{}#{id}", p.unwrap_or(f).trim_start_matches('/').to_lowercase());
        let mut cur = String::new();
        for tag in xml.split('<').skip(1) {
            let name = tag.split([' ', '>', '/', '\t', '\r', '\n']).next().unwrap_or("");
            let body = tag.split('>').next().unwrap_or("");
            let num = |k: &str| attr(body, k).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.);
            let idx = |k: &str| attr(body, k).and_then(|v| v.parse::<u32>().ok()).unwrap_or(u32::MAX);
            let at = || attr(body, "transform").map_or(SAME, |t| {
                let v: Vec<f32> = t.split_ascii_whitespace().filter_map(|x| x.parse().ok()).collect();
                if v.len() == 12 { [v[0], v[1], v[2], 0., v[3], v[4], v[5], 0., v[6], v[7], v[8], 0., v[9], v[10], v[11], 1.] } else { SAME }
            });
            match name {
                "object" => {
                    cur = key(None, attr(body, "id").unwrap_or(""));
                    all.entry(cur.clone()).or_default();
                }
                "vertex" => all.get_mut(&cur)?.points.push([num("x"), num("y"), num("z")]),
                "triangle" => all.get_mut(&cur)?.faces.push([idx("v1"), idx("v2"), idx("v3")]),
                "component" => {
                    let to = key(attr(body, "p:path"), attr(body, "objectid").unwrap_or(""));
                    all.get_mut(&cur)?.parts.push((to, at()));
                }
                "item" if attr(body, "objectid").is_some() => build.push((key(attr(body, "p:path"), attr(body, "objectid").unwrap_or("")), at())),
                _ => {}
            }
        }
    }
    if build.is_empty() {
        build = all.keys().map(|k| (k.clone(), SAME)).collect();
    }
    let mut raw: Raw = Default::default();
    let mut todo: Vec<(String, M4, u32)> = build.into_iter().map(|(k, m)| (k, m, 0)).collect();
    let mut steps = 0;
    while let Some((k, m, deep)) = todo.pop() {
        steps += 1;
        let Some(p) = all.get(&k).filter(|_| deep < 32 && steps < 100_000) else { continue };
        let base = raw.0.len() as u32;
        raw.0.extend(p.points.iter().map(|v| place(&m, *v)));
        raw.1.extend(p.faces.iter().map(|f| f.map(|i| i.saturating_add(base))));
        todo.extend(p.parts.iter().map(|(k, n)| (k.clone(), times(&m, n), deep + 1)));
    }
    Some(raw)
}
/// A value in a tag: `x="1"`.
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = tag[from..].find(name) {
        let i = from + i;
        let rest = tag[i + name.len()..].trim_start();
        if tag[..i].ends_with([' ', '\t', '\n', '\r']) && rest.starts_with('=') {
            let v = rest[1..].trim_start();
            let q = v.chars().next().filter(|c| *c == '"' || *c == '\'')?;
            return v[1..].split(q).next();
        }
        from = i + name.len();
    }
    None
}

/* ---- painting ---- */

/// Where one looks from: round the model and over it, in radians, and how near.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
}
impl Default for View {
    fn default() -> View {
        View { yaw: 0.62, pitch: 0.42, zoom: 1. }
    }
}

impl Mesh {
    /// A picture of the model on nothing, `w` by `h`, four bytes a pixel (red, green, blue, how solid).
    /// `color` is what it is made of; the light falls from the upper left, as on everything else.
    pub fn render(&self, w: usize, h: usize, view: View, color: Color) -> Vec<u8> {
        let (w, h) = (w.clamp(1, 4096), h.clamp(1, 4096));
        // four looks at every pixel keep the edges smooth
        let k = if w * h <= 1_600_000 { 2 } else { 1 };
        let (sw, sh) = (w * k, h * k);
        let hands = std::thread::available_parallelism().map_or(4, |n| n.get()).min(16);
        let (sy, cy, sx, cx) = (view.yaw.sin(), view.yaw.cos(), view.pitch.sin(), view.pitch.cos());
        let turn = |p: P3| {
            let (x, z) = (p[0] * cy + p[2] * sy, p[2] * cy - p[0] * sy);
            [x, p[1] * cx - z * sx, p[1] * sx + z * cx]
        };
        const EYE: f32 = 3.6;
        // the ball round the model, seen from there, fills nine tenths of the shorter side
        let scale = sw.min(sh) as f32 * 0.45 * view.zoom.clamp(0.1, 20.) * (EYE * EYE - 1.).sqrt();
        let project = |p: P3| {
            let s = scale / (EYE - p[2]).max(0.05);
            [sw as f32 / 2. + p[0] * s, sh as f32 / 2. - p[1] * s, 1. / (EYE - p[2]).max(0.05)]
        };
        let many = |n: usize| n.div_ceil(hands).max(4096);

        let mut at = vec![[0f32; 3]; self.points.len()];
        let mut to = vec![[0f32; 3]; self.points.len()];
        std::thread::scope(|s| {
            let n = many(self.points.len());
            for (((p, m), a), t) in self.points.chunks(n).zip(self.normals.chunks(n)).zip(at.chunks_mut(n)).zip(to.chunks_mut(n)) {
                s.spawn(move || {
                    for i in 0..p.len() {
                        a[i] = project(turn(p[i]));
                        t[i] = turn(m[i]);
                    }
                });
            }
        });

        // which faces reach into which strip of the picture
        let rows = sh.div_ceil(hands);
        let strips: Vec<Vec<Vec<u32>>> = std::thread::scope(|s| {
            let n = many(self.faces.len());
            let jobs: Vec<_> = self.faces.chunks(n).enumerate().map(|(c, f)| {
                let at = &at;
                s.spawn(move || {
                    let mut out = vec![Vec::new(); hands];
                    for (i, f) in f.iter().enumerate() {
                        let [a, b, c_] = f.map(|i| at[i as usize]);
                        let (y0, y1) = (a[1].min(b[1]).min(c_[1]), a[1].max(b[1]).max(c_[1]));
                        if y1 < 0. || y0 >= sh as f32 || a[0].max(b[0]).max(c_[0]) < 0. || a[0].min(b[0]).min(c_[0]) >= sw as f32 {
                            continue;
                        }
                        for strip in &mut out[y0.max(0.) as usize / rows..=(y1.min(sh as f32 - 1.) as usize / rows).min(hands - 1)] {
                            strip.push((c * n + i) as u32);
                        }
                    }
                    out
                })
            }).collect();
            jobs.into_iter().map(|j| j.join().unwrap_or_default()).collect()
        });

        // light: one lamp up and to the left, the sky, a little shine, and an edge against the dark
        let lamp = unit([-0.55, 0.75, 0.62]);
        let half = unit([lamp[0], lamp[1], lamp[2] + 1.]);
        let lin = |v: u32| { let c = (v & 255) as f32 / 255.; if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) } };
        let body = [lin(color.0 >> 24), lin(color.0 >> 16), lin(color.0 >> 8)];
        let shade = |n: P3| -> [f32; 3] {
            let n = unit(n);
            let n = if n[2] < 0. { n.map(|v| -v) } else { n };
            let (key, sky) = (dot(n, lamp).max(0.), 0.5 + 0.5 * n[1]);
            let shine = dot(n, half).max(0.).powi(40) * 0.16;
            let edge = (1. - n[2]).powi(4) * 0.12;
            let l = 0.08 + 0.2 * sky + 0.82 * key;
            body.map(|c| c * l + shine + edge)
        };

        let mut big = vec![[0f32; 4]; sw * sh];
        std::thread::scope(|s| {
            for (strip, out) in big.chunks_mut(rows * sw).enumerate() {
                let (at, to, strips, shade) = (&at, &to, &strips, &shade);
                s.spawn(move || {
                    let top = strip * rows;
                    let high = out.len() / sw;
                    let mut near = vec![0f32; out.len()];
                    for i in strips.iter().flat_map(|c| &c[strip]) {
                        let f = self.faces[*i as usize];
                        let [a, b, c] = f.map(|i| at[i as usize]);
                        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
                        if area.abs() < 1e-6 {
                            continue;
                        }
                        // a corner keeps its own flat side where the surface breaks, and is round elsewhere
                        let [p, q, r] = f.map(|i| self.points[i as usize]);
                        let flat = unit(turn(cross(sub(q, p), sub(r, p))));
                        let n = f.map(|i| { let m = to[i as usize]; if dot(m, flat) > 0.93 { m } else { flat } });
                        let same = n[0] == n[1] && n[1] == n[2];
                        let plain = if same { shade(n[0]) } else { [0.; 3] };
                        let x0 = a[0].min(b[0]).min(c[0]).max(0.) as usize;
                        let x1 = (a[0].max(b[0]).max(c[0]).ceil() as usize).min(sw);
                        let y0 = (a[1].min(b[1]).min(c[1]).max(0.) as usize).max(top);
                        let y1 = (a[1].max(b[1]).max(c[1]).ceil() as usize).min(top + high);
                        let inv = 1. / area;
                        for y in y0..y1 {
                            let py = y as f32 + 0.5;
                            let row = (y - top) * sw;
                            for x in x0..x1 {
                                let px = x as f32 + 0.5;
                                let u = ((b[0] - px) * (c[1] - py) - (b[1] - py) * (c[0] - px)) * inv;
                                let v = ((c[0] - px) * (a[1] - py) - (c[1] - py) * (a[0] - px)) * inv;
                                let t = 1. - u - v;
                                if u < 0. || v < 0. || t < 0. {
                                    continue;
                                }
                                let z = u * a[2] + v * b[2] + t * c[2];
                                let k = row + x;
                                if z > near[k] {
                                    near[k] = z;
                                    let l = if same { plain } else { shade([0, 1, 2].map(|i| n[0][i] * u + n[1][i] * v + n[2][i] * t)) };
                                    out[k] = [l[0], l[1], l[2], 1.];
                                }
                            }
                        }
                    }
                });
            }
        });

        let gam: Vec<u8> = (0..=1024).map(|i| { let c = i as f32 / 1024.; ((if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1. / 2.4) - 0.055 }) * 255.).round() as u8 }).collect();
        let mut out = vec![0u8; w * h * 4];
        for (y, row) in out.chunks_mut(w * 4).enumerate() {
            for (x, p) in row.chunks_mut(4).enumerate() {
                let mut s = [0f32; 4];
                for j in 0..k {
                    for i in 0..k {
                        let c = big[(y * k + j) * sw + x * k + i];
                        (0..4).for_each(|n| s[n] += c[n]);
                    }
                }
                if s[3] > 0. {
                    (0..3).for_each(|n| p[n] = gam[((s[n] / s[3]).clamp(0., 1.) * 1024.) as usize]);
                    p[3] = (s[3] / (k * k) as f32 * 255.).round() as u8;
                }
            }
        }
        out
    }
}
