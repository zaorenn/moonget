//! Moonstone, the surface every FoolMoon app is cut from, worked out from a few choices.
//!
//! The launcher writes what was chosen to `theme.json`; every app reads it here and gets the same
//! colours, shadows and corners, already checked so that the words on them can be read. The same
//! sums are in the launcher's `src/ui/material.ts`, for pages; `tests/looks.json` holds both to the
//! same answers.

use crate::shared;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/* ---- colour ---- */

/// A colour as 0xRRGGBBAA.
#[derive(Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Color(pub u32);

impl Color {
    pub const WHITE: Color = Color(0xFFFF_FFFF);
    pub const BLACK: Color = Color(0x0000_00FF);

    /// `#rgb`, `#rrggbb` or `#rrggbbaa`.
    pub fn parse(s: &str) -> Option<Color> {
        let h = s.trim().trim_start_matches('#');
        if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let n = u32::from_str_radix(h, 16).ok()?;
        match h.len() {
            3 => Some(Color((((n >> 8) & 15) * 0x11) << 24 | (((n >> 4) & 15) * 0x11) << 16 | ((n & 15) * 0x11) << 8 | 255)),
            6 => Some(Color(n << 8 | 255)),
            8 => Some(Color(n)),
            _ => None,
        }
    }
    /// 0xRRGGBB, without how clear it is.
    pub fn rgb(self) -> u32 {
        self.0 >> 8
    }
    pub fn alpha(self) -> f32 {
        (self.0 & 255) as f32 / 255.
    }
    pub fn with_alpha(self, a: f64) -> Color {
        Color(self.0 & !255 | byte(a))
    }
    /// This colour moved towards another by `k` (0…1); how clear it is stays.
    pub fn toward(self, to: Color, k: f64) -> Color {
        let (a, b) = (self.parts(), to.parts());
        Color(pack([0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * k)).0 & !255 | self.0 & 255)
    }
    fn parts(self) -> [f64; 3] {
        [24, 16, 8].map(|s| ((self.0 >> s) & 255) as f64 / 255.)
    }
    fn luminance(self) -> f64 {
        let [r, g, b] = self.parts().map(lin);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }
    /// How well one can be read on the other (WCAG): 4.5 is enough for text, 1 is the same colour.
    pub fn contrast(self, other: Color) -> f64 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
    /// For Windows' own calls: 0x00BBGGRR.
    pub fn colorref(self) -> u32 {
        ((self.0 >> 8) & 255) << 16 | ((self.0 >> 16) & 255) << 8 | self.0 >> 24
    }
}
impl std::fmt::Display for Color {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0 & 255 == 255 {
            write!(f, "#{:06x}", self.rgb())
        } else {
            write!(f, "#{:08x}", self.0)
        }
    }
}
impl std::fmt::Debug for Color {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self}")
    }
}
impl Serialize for Color {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}
impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Color, D::Error> {
        Color::parse(&String::deserialize(d)?).ok_or_else(|| serde::de::Error::custom("not a colour"))
    }
}

fn byte(v: f64) -> u32 {
    (v.clamp(0., 1.) * 255.).round() as u32
}
fn pack(c: [f64; 3]) -> Color {
    Color(byte(c[0]) << 24 | byte(c[1]) << 16 | byte(c[2]) << 8 | 255)
}
fn lin(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}
fn gam(c: f64) -> f64 {
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1. / 2.4) - 0.055
    }
}

/// Lightness, strength and hue as the eye takes them (OKLCH): a step up looks the same on any colour.
type Lch = [f64; 3];
fn to_lch(c: Color) -> Lch {
    let [r, g, b] = c.parts().map(lin);
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    let a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
    let bb = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
    [0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s, a.hypot(bb), bb.atan2(a)]
}
fn raw([l, c, h]: Lch) -> [f64; 3] {
    let (a, b) = (c * h.cos(), c * h.sin());
    let x = (l + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let y = (l - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let z = (l - 0.0894841775 * a - 1.291485548 * b).powi(3);
    [4.0767416621 * x - 3.3077115913 * y + 0.2309699292 * z, -1.2684380046 * x + 2.6097574011 * y - 0.3413193965 * z, -0.0041960863 * x - 0.7034186147 * y + 1.707614701 * z]
}
/// Back to a colour a screen can show; one it cannot gives up strength, not lightness or hue.
fn from_lch([l, c, h]: Lch) -> Color {
    let l = l.clamp(0., 1.);
    let fits = |c: f64| raw([l, c, h]).iter().all(|v| (-0.0005..=1.0005).contains(v));
    let (mut lo, mut hi) = (0., c.max(0.));
    if !fits(hi) {
        for _ in 0..18 {
            let mid = (lo + hi) / 2.;
            if fits(mid) {
                lo = mid
            } else {
                hi = mid
            }
        }
        hi = lo;
    }
    pack(raw([l, hi, h]).map(|v| gam(v.clamp(0., 1.))))
}
/// `c` made lighter or darker, as little as it takes, until it stands out from every ground by `want`.
fn readable(c: Color, grounds: &[Color], want: f64) -> Color {
    let lch = to_lch(c);
    let ok = |c: Color| grounds.iter().all(|g| c.contrast(*g) >= want);
    let at = |l: f64| from_lch([l, lch[1], lch[2]]);
    if ok(at(lch[0])) {
        return at(lch[0]);
    }
    let up = grounds[0].luminance() < 0.2;
    let (mut lo, mut hi) = (lch[0], if up { 1. } else { 0. });
    if !ok(at(hi)) {
        return if up { Color::WHITE } else { Color::BLACK };
    }
    for _ in 0..20 {
        let mid = (lo + hi) / 2.;
        if ok(at(mid)) {
            hi = mid
        } else {
            lo = mid
        }
    }
    at(hi)
}

/* ---- what can be chosen ---- */

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Material {
    #[default]
    Moonstone,
    Glass,
    Frost,
    Obsidian,
    Ceramic,
    Titanium,
    Paper,
    /// Liquid glass in daylight: a pale, clear pane with a bright edge.
    Crystal,
}
impl Material {
    pub const ALL: [Material; 8] = [Material::Moonstone, Material::Glass, Material::Frost, Material::Obsidian, Material::Ceramic, Material::Titanium, Material::Paper, Material::Crystal];
    pub fn id(self) -> &'static str {
        ["moonstone", "glass", "frost", "obsidian", "ceramic", "titanium", "paper", "crystal"][self as usize]
    }
    pub fn of(id: &str) -> Option<Material> {
        Material::ALL.into_iter().find(|m| m.id() == id)
    }
    /// Liquid glass, by night (`Glass`) and by day (`Crystal`).
    pub fn liquid(self) -> bool {
        matches!(self, Material::Glass | Material::Crystal)
    }
    /// How clear it may be made: glass nearly all the way, stone only so far.
    pub fn clearest(self) -> f64 {
        if self.liquid() {
            0.95
        } else {
            0.6
        }
    }
    /// How the material is finished when nothing was changed.
    pub fn finish(self) -> Finish {
        recipe(self).finish
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Texture {
    Grain,
    Brushed,
    Paper,
}

/// 0…1 each, but `clear` (0…0.6, for liquid glass 0…0.95), `blur` and `radius` (pixels) and `angle`: where the light comes
/// from, in degrees round like a clock, 315 the upper left.
///
/// Glass is made of seven of them: `gloss` is what its rim reflects, `tint` how strongly it is coloured, `clear` how much comes
/// through, `blur` how soft that is, `refract` how far the edge bends it, `fringe` how far that parts red from blue, `shadow` what it throws under itself.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Finish {
    pub depth: f64,
    pub soft: f64,
    pub gloss: f64,
    pub grain: f64,
    pub clear: f64,
    pub blur: f64,
    pub radius: f64,
    pub angle: f64,
    pub tint: f64,
    pub refract: f64,
    pub fringe: f64,
    pub shadow: f64,
}

struct Recipe {
    light: bool,
    /// Lightness, strength and hue of the stone when no colour was picked for it.
    l: f64,
    c: f64,
    hue: Option<f64>,
    /// Steps in lightness to what is pressed in, raised, and the ground of a window.
    sunk: f64,
    raise: f64,
    canvas: f64,
    texture: Texture,
    finish: Finish,
}
fn recipe(m: Material) -> Recipe {
    let r = |light, [l, c]: [f64; 2], [sunk, raise, canvas]: [f64; 3], [depth, soft, gloss, grain, clear, blur, radius, angle]: [f64; 8], texture| Recipe { light, l, c, hue: None, sunk, raise, canvas, texture, finish: Finish { depth, soft, gloss, grain, clear, blur, radius, angle, tint: 0.5, refract: if m.liquid() { 0.65 } else { 0.5 }, fringe: if m.liquid() { 0.35 } else { 0. }, shadow: 0.5 } };
    match m {
        Material::Moonstone => r(false, [0.222, 0.008], [-0.038, 0.03, -0.018], [0.5, 0.5, 0.35, 0.25, 0.06, 28., 12., 315.], Texture::Grain),
        Material::Glass => r(false, [0.215, 0.01], [-0.045, 0.035, -0.02], [0.35, 0.55, 0.8, 0., 0.7, 20., 16., 315.], Texture::Grain),
        Material::Frost => r(false, [0.262, 0.01], [-0.045, 0.04, -0.02], [0.3, 0.7, 0.45, 0.35, 0.26, 40., 14., 315.], Texture::Grain),
        Material::Obsidian => r(false, [0.148, 0.006], [-0.03, 0.03, -0.018], [0.4, 0.35, 0.9, 0., 0., 24., 12., 315.], Texture::Grain),
        Material::Ceramic => r(true, [0.918, 0.008], [-0.03, 0.022, -0.014], [0.6, 0.65, 0.6, 0.08, 0., 24., 14., 315.], Texture::Grain),
        Material::Titanium => r(false, [0.312, 0.005], [-0.05, 0.034, -0.022], [0.3, 0.25, 0.5, 0.5, 0., 24., 8., 300.], Texture::Brushed),
        Material::Crystal => r(true, [0.952, 0.012], [-0.03, 0.02, -0.016], [0.3, 0.75, 0.9, 0., 0.62, 22., 16., 315.], Texture::Grain),
        Material::Paper => Recipe { hue: Some(1.45), ..r(true, [0.93, 0.02], [-0.028, 0.02, -0.012], [0.18, 0.4, 0.1, 0.6, 0., 20., 10., 315.], Texture::Paper) },
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Base {
    /// Warm stone and the red of an eclipse.
    #[default]
    Blood,
    /// Cool stone and the silver of a moon that is barely there.
    New,
}
impl Base {
    fn hue(self) -> f64 {
        if self == Base::New {
            4.6
        } else {
            0.35
        }
    }
    pub fn accent(self) -> Color {
        Color(if self == Base::New { 0xB9C4_D9FF } else { 0xDB30_36FF })
    }
}

/// What was chosen. Everything left out is the material's or the theme's own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub base: Base,
    pub material: Material,
    pub stone: Option<Color>,
    pub accent: Option<Color>,
    /// `depth`, `soft`, `gloss`, `grain`, `clear`, `blur`, `radius`, `angle`, as far as they were changed.
    pub finish: Map<String, Value>,
    /// Colours a theme pack brings for its words (`t`, `t2`, `t3`, `ok`, `bad`), kept as far as they can be read.
    pub ink: Vec<(String, Color)>,
}

/* ---- what comes out ---- */

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tokens {
    pub light: bool,
    /// The window's ground, the stone, what is raised out of it, pressed into it and floats over it.
    pub canvas: Color,
    pub stone: Color,
    pub raise: Color,
    pub sunk: Color,
    pub float: Color,
    /// Words: what matters, what explains, what is only there to be found.
    pub ink1: Color,
    pub ink2: Color,
    pub ink3: Color,
    /// A hairline between rows, and the edge of something.
    pub line: Color,
    pub edge: Color,
    /// The accent as a fill, the accent as ink, the ink on it, and a breath of it behind a selection.
    pub accent: Color,
    pub accent_ink: Color,
    pub on_accent: Color,
    pub accent_soft: Color,
    pub ok: Color,
    pub warn: Color,
    pub bad: Color,
    pub hi: Color,
    pub sh: Color,
    pub rim: Color,
    pub rim_shade: Color,
}

/// One shadow of a relief, in pixels.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shade {
    pub inset: bool,
    pub x: f64,
    pub y: f64,
    pub blur: f64,
    pub color: Color,
}

/// Finished shadows: small, usual and large raised; a groove and a pressed control; floating glass.
#[derive(Clone, PartialEq, Debug)]
pub struct Relief {
    pub raise1: Vec<Shade>,
    pub raise2: Vec<Shade>,
    pub raise3: Vec<Shade>,
    pub sink1: Vec<Shade>,
    pub sink2: Vec<Shade>,
    pub float: Vec<Shade>,
}

/// A pane of glass in numbers, the same for whoever draws it: the live glass behind a window (crates/rf-glass) or a page of the
/// launcher (src/ui/glass.ts). What is behind is blurred (`sigma`, pixels), its colours made `saturate` times as strong, multiplied
/// by `gain`, raised by `lift`, then covered by `tint` to the share `density`. `gain` and `lift` keep words readable: on dark glass
/// white behind it is dimmed, under light glass black is raised.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Glass {
    pub sigma: f64,
    pub saturate: f64,
    pub gain: f64,
    pub lift: f64,
    pub tint: Color,
    pub density: f64,
    pub refract: f64,
    pub fringe: f64,
    pub reflect: f64,
    pub shadow: f64,
    pub angle: f64,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Look {
    pub glass: Glass,
    pub material: Material,
    pub texture: Texture,
    pub finish: Finish,
    pub tokens: Tokens,
    /// Where shade falls.
    pub fall: (f64, f64),
    pub relief: Relief,
}

fn milli(v: f64) -> f64 {
    (v * 1000. + 0.5).floor() / 1000.
}

fn tenth(v: f64) -> f64 {
    // as JavaScript rounds: a half goes up
    (v * 10. + 0.5).floor() / 10. + 0.
}

impl Choice {
    /// Works the choices out.
    pub fn resolve(&self) -> Look {
        let r = recipe(self.material);
        let num = |k: &str, lo: f64, hi: f64, own: f64| self.finish.get(k).and_then(Value::as_f64).filter(|v| v.is_finite()).map_or(own, |v| v.clamp(lo, hi));
        let o = r.finish;
        let f = Finish { depth: num("depth", 0., 1., o.depth), soft: num("soft", 0., 1., o.soft), gloss: num("gloss", 0., 1., o.gloss), grain: num("grain", 0., 1., o.grain), clear: num("clear", 0., self.material.clearest(), o.clear), blur: num("blur", 0., 60., o.blur), radius: num("radius", 4., 22., o.radius), angle: num("angle", 0., 360., o.angle), tint: num("tint", 0., 1., o.tint), refract: num("refract", 0., 1., o.refract), fringe: num("fringe", 0., 1., o.fringe), shadow: num("shadow", 0., 1., o.shadow) };

        // the stone: a colour picked for a light material is taken as it is, for a dark one only tints it
        let p = self.stone.map(to_lch);
        let light = r.light && !p.is_some_and(|p| p[0] < 0.6);
        let l = match p {
            Some(p) if light => p[0].clamp(0.8, 0.955),
            _ if light => r.l,
            _ if r.light => 0.222,
            Some(p) => r.l + ((p[0] - 0.22) * 0.35).clamp(-0.05, 0.06),
            None => r.l,
        };
        // the tint: at half strength as strong as stone may be, below it fades to grey, above it is coloured glass
        let cap = if light { 0.06 } else { 0.045 };
        let most = if f.tint <= 0.5 { cap * f.tint * 2. } else { cap + (f.tint - 0.5) * if light { 0.14 } else { 0.2 } };
        let c = p.map_or(r.c * (f.tint * 2.).min(1.), |p| p[1].min(most));
        let h = p.filter(|p| p[1] > 0.004).map_or(r.hue.unwrap_or(self.base.hue()), |p| p[2]);
        let at = |dl: f64| from_lch([l + dl, c, h]);
        let (stone, raise, sunk, canvas, float) = (at(0.), at(r.raise), at(r.sunk), at(r.canvas), at(if light { 0.03 } else { r.raise + 0.012 }));

        // ink: held to the contrast it needs on the ground that is hardest to read on. The desktop
        // shines through clear stone, evened out by Windows to about this grey.
        let behind = stone.toward(Color(if light { 0xEFEF_EFFF } else { 0x3030_30FF }), f.clear);
        let grounds = if light { [sunk, canvas, behind] } else { [float, raise, behind] };
        let own = |k: &str| self.ink.iter().find(|(n, _)| n == k).map(|(_, c)| *c);
        let ink = |l: f64, want: f64, own: Option<Color>| readable(own.unwrap_or_else(|| from_lch([l, (c * 0.6 + 0.003).min(0.012), h])), &grounds, want);
        let ink1 = ink(if light { 0.23 } else { 0.955 }, if own("t").is_some() { 7. } else { 12. }, own("t"));
        let ink2 = ink(if light { 0.42 } else { 0.78 }, 6.4, own("t2"));
        let ink3 = ink(if light { 0.53 } else { 0.64 }, 4.6, own("t3"));

        // the accent as a fill carries the ink that reads best on it; as ink it is moved until it reads
        let wanted = self.accent.unwrap_or(self.base.accent());
        let deep = from_lch([0.17, 0.01, h]);
        let white = Color::WHITE.contrast(wanted);
        let on_accent = if white >= 4.5 || white > deep.contrast(wanted) { Color::WHITE } else { deep };
        let accent = if on_accent.contrast(wanted) >= 4.5 { wanted } else { readable(wanted, &[on_accent], 4.5) };

        // glass over anything at all: over white (or black) words must still be read, so that much of it is taken away
        let density = milli(1. - f.clear);
        let reads = |g: f64| {
            let c = pack([g; 3]).toward(stone, density);
            ink1.contrast(c) >= 4.6 && ink2.contrast(c) >= 3.
        };
        let (mut gain, mut lift) = (1., 0.);
        if !reads(if light { 0. } else { 1. }) {
            let (mut lo, mut hi) = (0., 1.);
            for _ in 0..12 {
                let mid = (lo + hi) / 2.;
                if reads(if light { 1. - mid } else { mid }) {
                    lo = mid
                } else {
                    hi = mid
                }
            }
            gain = lo;
            lift = if light { 1. - lo } else { 0. };
        }
        let glass = Glass { sigma: milli(f.blur * 0.37), saturate: 1.8, gain: milli(gain), lift: milli(lift), tint: stone, density, refract: f.refract, fringe: f.fringe, reflect: f.gloss, shadow: f.shadow, angle: f.angle };

        let rad = f.angle.to_radians();
        let fall = (-rad.sin(), rad.cos());
        let hi = Color::WHITE.with_alpha(if light { 0.55 + f.gloss * 0.4 } else { 0.028 + f.gloss * 0.05 });
        let sh = if light { from_lch([0.45, 0.03, h]) } else { Color::BLACK }.with_alpha(if light { 0.1 + f.depth * 0.2 } else { 0.22 + f.depth * 0.42 });

        let shade = |inset, x: f64, y: f64, blur: f64, color| Shade { inset, x: tenth(x), y: tenth(y), blur: tenth(blur), color };
        // one light for every shadow: each size keeps the direction and only moves further and spreads
        let cast = |d: f64, spread: f64| {
            let (k, s) = (0.35 + f.depth * 1.3, 0.5 + f.soft);
            let (x, y) = (fall.0 * d * k, fall.1 * d * k);
            [shade(false, -x * 0.8, -y * 0.8, spread * s * 0.8, hi), shade(false, x, y, spread * s, sh)]
        };
        // the edge that catches the light
        let lip = |a: f64| shade(true, -fall.0 * 0.7, if -fall.1 >= 0. { -0.7 } else { 1. }, 0., Color::WHITE.with_alpha(if light { 0.5 } else { 0.045 } + a * f.gloss * if light { 0.5 } else { 0.1 }));
        let well = |d: f64, spread: f64| {
            let (k, s) = (0.35 + f.depth * 1.1, 0.5 + f.soft);
            let (x, y) = (fall.0 * d * k, fall.1 * d * k);
            vec![shade(true, x, y, spread * s, sh), shade(true, -x * 0.6, -y * 0.6, spread * s * 0.5, hi)]
        };
        let up = |a: f64, d: f64, spread: f64| std::iter::once(lip(a)).chain(cast(d, spread)).collect::<Vec<_>>();
        let own_or = |k: &str, a: u32, b: u32| own(k).unwrap_or(Color(if light { a } else { b }));
        Look {
            glass,
            material: self.material,
            texture: r.texture,
            finish: f,
            fall,
            tokens: Tokens {
                light,
                canvas,
                stone,
                raise,
                sunk,
                float,
                ink1,
                ink2,
                ink3,
                line: ink1.with_alpha(if light { 0.1 } else { 0.075 }),
                edge: ink1.with_alpha(if light { 0.17 } else { 0.14 }),
                accent,
                accent_ink: readable(wanted, &grounds, 4.6),
                on_accent,
                accent_soft: accent.with_alpha(if light { 0.14 } else { 0.2 }),
                ok: readable(own_or("ok", 0x1F8A_55FF, 0x57C7_93FF), &grounds, 4.5),
                warn: readable(Color(if light { 0x9A65_10FF } else { 0xE0AB_55FF }), &grounds, 4.5),
                bad: readable(own_or("bad", 0xC02A_2FFF, 0xFF7A_74FF), &grounds, 4.5),
                hi,
                sh,
                rim: Color::WHITE.with_alpha(if light { 0.85 } else { 0.1 + f.gloss * 0.26 }),
                rim_shade: if light { from_lch([0.4, 0.02, h]) } else { Color::BLACK }.with_alpha(if light { 0.14 } else { 0.4 }),
            },
            relief: Relief {
                raise1: up(0.8, 1.1, 3.),
                raise2: up(0.9, 2.2, 7.),
                raise3: up(1., 4.5, 16.),
                sink1: well(1.4, 3.5),
                sink2: well(2.2, 6.),
                float: cast(3., 12.).into_iter().chain([shade(false, fall.0 * 8., (fall.1 * 18.).max(10.), 44., Color::BLACK.with_alpha(if light { 0.4 } else { 0.92 } * f.shadow))]).collect(),
            },
        }
    }

    /// A choice as it is written down: today's way, or the way of launchers before Moonstone.
    pub fn read(v: &Value) -> Choice {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("");
        let n = |k: &str| v.get(k).and_then(Value::as_f64);
        let colors = v.get("colors").and_then(Value::as_object);
        let color = |k: &str| Color::parse(s(k)).or_else(|| colors.and_then(|c| Color::parse(c.get(if k == "accent" { "acc" } else { k })?.as_str()?)));
        let base = if s("base") == "new" { Base::New } else { Base::Blood };
        let words = v.get("ink").and_then(Value::as_object).or(colors);
        let ink = ["t", "t2", "t3", "ok", "bad"].into_iter().filter_map(|k| Some((k.to_owned(), Color::parse(words?.get(k)?.as_str()?)?))).collect();
        let finish = v.get("finish").and_then(Value::as_object).cloned();
        // names only the new choice has; crystal came after the old one was retired, so it never meant anything else
        let new = matches!(s("material"), "moonstone" | "obsidian" | "ceramic" | "titanium" | "crystal") || finish.is_some();
        if new {
            return Choice { base, material: Material::of(s("material")).unwrap_or_default(), stone: Color::parse(s("stone")), accent: color("accent"), finish: finish.unwrap_or_default(), ink };
        }
        let (paper, tint) = (Color::parse(s("paper")), color("tint"));
        let pale = |c: Option<Color>, own: u32| {
            let [r, g, b] = c.unwrap_or(Color(own)).parts();
            0.299 * r + 0.587 * g + 0.114 * b > 0.6
        };
        let opacity = n("opacity").filter(|o| *o > 0.01);
        let changed = opacity.is_some_and(|o| (o - 0.72).abs() > 0.011) || tint.is_some();
        let material = match s("material") {
            "frost" => Material::Frost,
            "paper" if pale(paper, 0xEFE8_DAFF) => Material::Paper,
            "neumorph" if pale(paper, 0xE7EB_F0FF) => Material::Ceramic,
            // tinted glass was what everyone had; only who changed it chose it
            "glass" if changed => Material::Glass,
            _ => Material::Moonstone,
        };
        let mut finish = Map::new();
        if let (Material::Glass | Material::Frost, Some(o)) = (material, opacity) {
            finish.insert("clear".into(), (1. - o).clamp(0., 0.6).into());
        }
        let stone = if matches!(material, Material::Paper | Material::Ceramic) { paper.filter(|p| p.0 != 0xEFE8_DAFF) } else { tint };
        Choice { base, material, stone, accent: color("accent"), finish, ink }
    }
}

/// Shadows as CSS writes them.
pub fn css(shades: &[Shade]) -> String {
    shades.iter().map(|s| format!("{}{}px {}px {}px {}", if s.inset { "inset " } else { "" }, s.x, s.y, s.blur, s.color)).collect::<Vec<_>>().join(",")
}

/* ---- theme.json ---- */

/// The look the user chose in the launcher, for every app.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub name: String,
    pub choice: Choice,
    /// Size of the words, in percent.
    pub font: f64,
    /// "full", "reduced" or "off".
    pub motion: String,
}

impl Default for Theme {
    fn default() -> Theme {
        Theme { name: "Blood Moon".into(), choice: Choice::default(), font: 100., motion: "full".into() }
    }
}

impl Theme {
    pub const FILE: &'static str = "theme.json";

    /// This program's look: its own when one was chosen for it alone (`theme.<app>.json`), else the one every app shares.
    pub fn load() -> Option<Theme> {
        own_file().and_then(|f| std::fs::read(shared::path(&f)).ok()).and_then(|b| Theme::parse(&b)).or_else(Theme::load_shared)
    }
    /// Whether FoolMoon's Settings ask for less motion, or none: an app whose own setting says nothing else keeps still then.
    pub fn calm() -> bool {
        Theme::load().is_some_and(|t| t.motion != "full")
    }
    /// The look every app shares, whatever this program chose for itself.
    pub fn load_shared() -> Option<Theme> {
        Theme::parse(&std::fs::read(shared::path(Theme::FILE)).ok()?)
    }
    /// The look chosen for one app alone, if any.
    pub fn load_for(app: &str) -> Option<Theme> {
        Theme::parse(&std::fs::read(shared::path(&file_for(app))).ok()?)
    }
    /// Gives one app a look of its own; the others keep the shared one.
    pub fn save_for(&self, app: &str) -> std::io::Result<()> {
        self.save_to(&shared::path(&file_for(app)))
    }
    /// The app goes back to the shared look.
    pub fn forget_for(app: &str) -> std::io::Result<()> {
        match std::fs::remove_file(shared::path(&file_for(app))) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
    pub fn parse(bytes: &[u8]) -> Option<Theme> {
        Theme::read(&shared::parse(bytes)?)
    }
    /// Writes it for every app: what was chosen, the answers for what cannot do the sums itself (a
    /// style sheet in the browser), and the same in the words of apps from before Moonstone.
    /// Nothing is written when nothing changed, so no app wakes for nothing.
    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(&shared::path(Theme::FILE))
    }
    fn save_to(&self, p: &std::path::Path) -> std::io::Result<()> {
        let (c, x) = (&self.choice, self.choice.resolve());
        let (t, f, r) = (&x.tokens, &x.finish, &x.relief);
        let clear = f.clear > 0.15;
        let mut v = serde_json::json!({
            "schema": 2, "name": self.name, "font": self.font, "motion": self.motion,
            "choice": { "base": c.base, "material": c.material, "stone": c.stone, "accent": c.accent, "finish": c.finish, "ink": c.ink.iter().cloned().collect::<std::collections::BTreeMap<_, _>>() },
            "tokens": t, "finish": f, "glass": x.glass, "texture": x.texture,
            "relief": { "raise1": css(&r.raise1), "raise2": css(&r.raise2), "raise3": css(&r.raise3), "sink1": css(&r.sink1), "sink2": css(&r.sink2), "float": css(&r.float) },
            "base": c.base, "accent": t.accent, "tint": if t.light { String::new() } else { t.stone.to_string() }, "paper": if t.light { t.stone.to_string() } else { String::new() },
            "material": if t.light { "paper" } else if clear { "glass" } else { "matte" },
            "opacity": 1. - f.clear, "blur": clear, "fullGlass": clear, "grain": f.grain > 0.3, "notchRadius": 18., "colors": { "acc": t.accent },
        });
        if let Some(Value::Object(mut old)) = shared::read::<Value>(p) {
            old.remove("updatedAt");
            if Some(&old) == v.as_object() {
                return Ok(());
            }
        }
        v["updatedAt"] = shared::now_ms().into();
        shared::write(p, &serde_json::to_vec_pretty(&v)?)
    }
    pub fn read(v: &Value) -> Option<Theme> {
        v.as_object()?;
        Some(Theme {
            name: v.get("name").and_then(Value::as_str).unwrap_or("").to_owned(),
            choice: Choice::read(v.get("choice").filter(|c| c.is_object()).unwrap_or(v)),
            font: v.get("font").and_then(Value::as_f64).filter(|f| *f >= 50.).map_or(100., |f| f.clamp(85., 125.)),
            motion: v.get("motion").and_then(Value::as_str).filter(|m| ["full", "reduced", "off"].contains(m)).unwrap_or("full").to_owned(),
        })
    }
}

/// Where one app's own look is kept, beside the shared `theme.json`.
pub fn file_for(app: &str) -> String {
    format!("theme.{}.json", app.to_ascii_lowercase())
}

/// This program's own look file, by the name of its program file: `moonfiles.exe` reads `theme.moonfiles.json`, `moonnotes-app.exe`
/// `theme.moonnotes.json`. Only FoolMoon's own programs have one.
pub fn own_file() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let stem = exe.file_stem()?.to_string_lossy().to_ascii_lowercase();
    let id = stem.strip_suffix("-app").unwrap_or(&stem);
    (id.starts_with("moon") && id.chars().all(|c| c.is_ascii_alphanumeric())).then(|| file_for(id))
}

#[cfg(test)]
mod own {
    #[test]
    fn each_app_has_its_own_file_beside_the_shared_one() {
        assert_eq!(super::file_for("MoonFiles"), "theme.moonfiles.json");
    }
}
