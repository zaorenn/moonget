//! Draws a model into a file of bare pixels: `cargo run --release --features mesh --example draw -- in.stl out.rgba 680 460`.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let m = foolmoon_core::mesh::load(a[1].as_ref()).expect("not a model");
    let (w, h) = (a[3].parse().unwrap(), a[4].parse().unwrap());
    let t = std::time::Instant::now();
    let px = m.render(w, h, Default::default(), foolmoon_core::Color(0x9AA0_AAFF));
    println!("{} faces in {:?}", m.faces.len(), t.elapsed());
    std::fs::write(&a[2], px).unwrap();
}
