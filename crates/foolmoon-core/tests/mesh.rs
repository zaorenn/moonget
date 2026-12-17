//! Models written here in every format, read back and painted.
#![cfg(feature = "mesh")]

use foolmoon_core::mesh::{load, Mesh, View};
use foolmoon_core::{zip::Zip, Color};
use std::path::PathBuf;

fn file(name: &str, bytes: &[u8]) -> PathBuf {
    let d = std::env::temp_dir().join(format!("foolmoon-mesh-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join(name);
    std::fs::write(&p, bytes).unwrap();
    p
}

/// A box 2 wide, 4 high and 1 deep (y upwards).
const CORNERS: [[f32; 3]; 8] = [[0., 0., 0.], [2., 0., 0.], [2., 4., 0.], [0., 4., 0.], [0., 0., 1.], [2., 0., 1.], [2., 4., 1.], [0., 4., 1.]];
const SIDES: [[u32; 4]; 6] = [[0, 3, 2, 1], [4, 5, 6, 7], [0, 1, 5, 4], [2, 3, 7, 6], [1, 2, 6, 5], [0, 4, 7, 3]];
fn tris() -> Vec<[u32; 3]> {
    SIDES.iter().flat_map(|s| [[s[0], s[1], s[2]], [s[0], s[2], s[3]]]).collect()
}

fn is_the_box(m: &Mesh, what: &str) {
    assert_eq!(m.faces.len(), 12, "{what}");
    for (a, b) in m.size.iter().zip([2., 4., 1.]) {
        assert!((a - b).abs() < 1e-3, "{what}: {:?}", m.size);
    }
    assert!(m.points.iter().all(|p| p.iter().map(|v| v * v).sum::<f32>() < 1.001), "{what}: does not fit");
}

fn stl(tri: &[[[f32; 3]; 3]]) -> Vec<u8> {
    let mut b = b"solid but binary all the same".to_vec();
    b.resize(80, 0);
    b.extend((tri.len() as u32).to_le_bytes());
    for t in tri {
        b.extend([0; 12]);
        t.iter().flatten().for_each(|v| b.extend(v.to_le_bytes()));
        b.extend([0; 2]);
    }
    b
}

/// A zip with one stored and one packed file, made by hand.
fn zipped(files: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for (i, (name, data)) in files.iter().enumerate() {
        let packed = if i % 2 == 0 { miniz_oxide::deflate::compress_to_vec(data, 6) } else { data.to_vec() };
        let method: u16 = if i % 2 == 0 { 8 } else { 0 };
        let at = out.len() as u32;
        let mut h = Vec::new();
        h.extend(20u16.to_le_bytes());
        h.extend(0u16.to_le_bytes());
        h.extend(method.to_le_bytes());
        h.extend([0; 8]);
        h.extend((packed.len() as u32).to_le_bytes());
        h.extend((data.len() as u32).to_le_bytes());
        h.extend((name.len() as u16).to_le_bytes());
        h.extend(0u16.to_le_bytes());
        out.extend(b"PK\x03\x04");
        out.extend(&h);
        out.extend(name.as_bytes());
        out.extend(&packed);
        list.extend(b"PK\x01\x02\x14\x00");
        list.extend(&h);
        list.extend([0; 10]);
        list.extend(at.to_le_bytes());
        list.extend(name.as_bytes());
    }
    let at = out.len() as u32;
    out.extend(&list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((list.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0; 2]);
    out
}

#[test]
fn every_format_gives_the_same_box() {
    let z_up = |p: [f32; 3]| [p[0], -p[2], p[1]];
    let flat: Vec<[[f32; 3]; 3]> = tris().iter().map(|t| t.map(|i| z_up(CORNERS[i as usize]))).collect();
    let m = load(&file("a.stl", &stl(&flat))).unwrap();
    is_the_box(&m, "stl");
    assert_eq!(m.points.len(), 8, "corners in one place become one");
    let text: String = flat.iter().map(|t| format!("facet normal 0 0 0\r\n outer loop\r\n{}endloop\r\nendfacet\r\n", t.map(|p| format!("  vertex {:e} {} {}\r\n", p[0], p[1], p[2])).concat())).collect();
    is_the_box(&load(&file("b.stl", format!("solid x\r\n{text}endsolid").as_bytes())).unwrap(), "stl as text");

    let v: String = CORNERS.iter().map(|p| format!("v {} {} {}\n", p[0], p[1], p[2])).collect();
    let f: String = SIDES.iter().enumerate().map(|(i, s)| if i % 2 == 0 { format!("f {}/1/1 {}/2/1 {}//1 {}\n", s[0] + 1, s[1] + 1, s[2] + 1, s[3] + 1) } else { format!("f {} {} {} {}\n", s[0] as i32 - 8, s[1] as i32 - 8, s[2] as i32 - 8, s[3] as i32 - 8) }).collect();
    is_the_box(&load(&file("a.obj", format!("# box\n{v}vn 0 0 1\n{f}").as_bytes())).unwrap(), "obj");

    let pts: String = CORNERS.iter().map(|p| format!("{} {} {} 200 10 10\n", p[0], p[1], p[2])).collect();
    let sides: String = SIDES.iter().map(|s| format!("4 {} {} {} {}\n", s[0], s[1], s[2], s[3])).collect();
    is_the_box(&load(&file("a.off", format!("COFF\n# c\n8 6 0\n{pts}{sides}").as_bytes())).unwrap(), "off");
    let head = |f: &str| format!("ply\nformat {f} 1.0\ncomment c\nelement vertex 8\nproperty float x\nproperty float y\nproperty float z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nelement face 6\nproperty list uchar int vertex_indices\nend_header\n");
    is_the_box(&load(&file("a.ply", format!("{}{pts}{sides}", head("ascii")).as_bytes())).unwrap(), "ply");
    for big in [false, true] {
        let mut b = head(if big { "binary_big_endian" } else { "binary_little_endian" }).into_bytes();
        let n4 = |v: [u8; 4], out: &mut Vec<u8>| if big { out.extend(v.iter().rev()) } else { out.extend(v) };
        for p in CORNERS {
            p.iter().for_each(|v| n4(v.to_le_bytes(), &mut b));
            b.extend([1, 2, 3]);
        }
        for s in SIDES {
            b.push(4);
            s.iter().for_each(|i| n4(i.to_le_bytes(), &mut b));
        }
        is_the_box(&load(&file("b.ply", &b)).unwrap(), "binary ply");
    }

    // glTF: half the size in the file, made whole and turned by its nodes
    let mut bin: Vec<u8> = CORNERS.iter().flat_map(|p| [p[1] / 2., p[0] / -2., p[2] / 2.]).flat_map(f32::to_le_bytes).collect();
    tris().iter().flatten().for_each(|i| bin.extend((*i as u16).to_le_bytes()));
    let json = serde_json::json!({ "asset": { "version": "2.0" }, "scene": 0, "scenes": [{ "nodes": [0] }],
        "nodes": [{ "scale": [2, 2, 2], "children": [1] }, { "mesh": 0, "rotation": [0, 0, 0.70710677, 0.70710677], "translation": [5, 0, 0] }],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 }, "indices": 1 }] }],
        "accessors": [{ "bufferView": 0, "componentType": 5126, "count": 8, "type": "VEC3" }, { "bufferView": 1, "componentType": 5123, "count": 36, "type": "SCALAR" }],
        "bufferViews": [{ "buffer": 0, "byteLength": 96 }, { "buffer": 0, "byteOffset": 96, "byteLength": 72 }], "buffers": [{ "byteLength": 168 }] })
    .to_string();
    let json = format!("{json}{}", " ".repeat((4 - json.len() % 4) % 4));
    let mut glb = b"glTF\x02\0\0\0\0\0\0\0".to_vec();
    glb.extend((json.len() as u32).to_le_bytes());
    glb.extend(b"JSON");
    glb.extend(json.as_bytes());
    glb.extend((bin.len() as u32).to_le_bytes());
    glb.extend(b"BIN\0");
    glb.extend(&bin);
    is_the_box(&load(&file("a.glb", &glb)).unwrap(), "glb");

    // 3MF: two boxes side by side from one drawing, the second in a part of its own
    let vs: String = CORNERS.iter().map(|p| z_up(*p)).map(|p| format!("<vertex x=\"{}\" y='{}' z=\"{}\"/>", p[0], p[1], p[2])).collect();
    let ts: String = tris().iter().map(|t| format!("<triangle v1=\"{}\" v2=\"{}\" v3=\"{}\" pid=\"1\"/>", t[0], t[1], t[2])).collect();
    let model = format!("<?xml version=\"1.0\"?><model><resources><object id=\"1\" type=\"model\"><mesh><vertices>{vs}</vertices><triangles>{ts}</triangles></mesh></object><object id=\"2\"><components><component objectid=\"1\" transform=\"1 0 0 0 1 0 0 0 1 3 0 0\"/></components></object></resources><build><item objectid=\"1\"/><item objectid=\"2\"/></build></model>");
    let z = file("a.3mf", &zipped(&[("3D/3dmodel.model", model.as_bytes()), ("[Content_Types].xml", b"<x/>")]));
    let m = load(&z).unwrap();
    assert_eq!((m.faces.len(), m.size.map(|v| v.round())), (24, [5., 4., 1.]));
    let mut zip = Zip::open(&z).unwrap();
    assert_eq!(zip.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["3D/3dmodel.model", "[Content_Types].xml"]);
    assert_eq!(zip.read("[content_types].xml", 100).unwrap(), b"<x/>");
    assert!(zip.read("3D/3dmodel.model", 10).is_err(), "larger than allowed");
}

#[test]
fn what_is_not_a_model_gives_nothing_and_never_stops_the_app() {
    for (name, b) in [("x.stl", &b""[..]), ("x.obj", b"f 1 2 3\nv 0 0 0"), ("x.ply", b"ply\nformat ascii 1.0\nelement vertex 99999999\nproperty float x\nend_header\n1"), ("x.off", b"OFF\n999999999 9 9"), ("x.glb", b"glTF\x02\0\0\0\xff\xff\xff\xff\xff\xff\xff\xff"), ("x.gltf", b"{}"), ("x.3mf", b"PK\x05\x06"), ("x.txt", b"hello")] {
        assert!(load(&file(name, b)).is_none(), "{name}");
    }
    // every way of cutting a good file short
    let flat: Vec<[[f32; 3]; 3]> = tris().iter().map(|t| t.map(|i| CORNERS[i as usize])).collect();
    let b = stl(&flat);
    (0..b.len()).step_by(7).for_each(|n| drop(load(&file("cut.stl", &b[..n]))));
}

#[test]
fn the_picture_is_lit_from_the_upper_left_and_quick() {
    // a ball of a million triangles
    let n = 708u32;
    let p = |i: u32, j: u32| { let (a, b) = (i as f32 / n as f32 * std::f32::consts::PI, (j % n) as f32 / n as f32 * std::f32::consts::TAU); [a.sin() * b.cos(), a.cos(), a.sin() * b.sin()] };
    let mut t = Vec::new();
    for i in 0..n { for j in 0..n { t.push([p(i, j), p(i + 1, j), p(i + 1, j + 1)]); t.push([p(i, j), p(i + 1, j + 1), p(i, j + 1)]); } }
    let f = file("ball.stl", &stl(&t));
    let at = std::time::Instant::now();
    let m = load(&f).unwrap();
    let read = at.elapsed();
    let at = std::time::Instant::now();
    let pic = m.render(680, 460, View::default(), Color::parse("#8a8f99").unwrap());
    println!("{} faces: read {read:?}, drawn {:?}", m.faces.len(), at.elapsed());
    let px = |x: usize, y: usize| { let i = (y * 680 + x) * 4; (pic[i] as u32 + pic[i + 1] as u32 + pic[i + 2] as u32, pic[i + 3]) };
    assert_eq!((px(2, 2).1, px(340, 230).1), (0, 255));
    assert!(px(260, 150).0 > px(430, 320).0 + 120, "{:?} {:?}", px(260, 150), px(430, 320));
    // fills the height without being cut off
    let rows = (0..460).filter(|y| (0..680).any(|x| px(x, *y).1 > 0)).count();
    assert!((400..=430).contains(&rows), "{rows}");
    if std::env::var_os("SHOW").is_some() {
        std::fs::write(std::env::temp_dir().join("ball.rgba"), &pic).unwrap();
    }
}
