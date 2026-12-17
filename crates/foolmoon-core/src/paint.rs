//! Moonstone painted straight into pixels, for a window that has to be there at once: no page to
//! load, no graphics device to wake, nothing left in memory once it is gone.
//!
//! Pixels are as Windows keeps them, 0xAARRGGBB with the top row first. Colours are laid over what
//! is there; a picture that started out empty ends up premultiplied, the way a layered window takes
//! it.

use crate::theme::{Color, Look, Shade};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    /// The rectangle two points span, whichever way round they are.
    pub fn span(a: (f32, f32), b: (f32, f32)) -> Rect {
        Rect { x: a.0.min(b.0), y: a.1.min(b.1), w: (a.0 - b.0).abs(), h: (a.1 - b.1).abs() }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn mid(&self) -> (f32, f32) {
        (self.x + self.w / 2., self.y + self.h / 2.)
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0. || self.h <= 0.
    }
    pub fn holds(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn grow(&self, d: f32) -> Rect {
        Rect { x: self.x - d, y: self.y - d, w: self.w + 2. * d, h: self.h + 2. * d }
    }
    pub fn moved(&self, dx: f32, dy: f32) -> Rect {
        Rect { x: self.x + dx, y: self.y + dy, ..*self }
    }
    pub fn cut(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        Rect { x, y, w: (self.right().min(o.right()) - x).max(0.), h: (self.bottom().min(o.bottom()) - y).max(0.) }
    }
    pub fn join(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect { x, y, w: self.right().max(o.right()) - x, h: self.bottom().max(o.bottom()) - y }
    }
    /// Pushed back inside `o` as far as it fits.
    pub fn within(&self, o: &Rect) -> Rect {
        Rect { x: self.x.min(o.right() - self.w).max(o.x), y: self.y.min(o.bottom() - self.h).max(o.y), ..*self }
    }
    pub fn toward(&self, o: &Rect, k: f32) -> Rect {
        let m = |a: f32, b: f32| a + (b - a) * k;
        Rect { x: m(self.x, o.x), y: m(self.y, o.y), w: m(self.w, o.w), h: m(self.h, o.h) }
    }
}

/// How far a point is from the edge of a rounded rectangle; less than nothing inside it.
fn edge(r: &Rect, rad: f32, x: f32, y: f32) -> f32 {
    let (qx, qy) = round(r, rad, x, y);
    qx.max(0.).hypot(qy.max(0.)) + qx.max(qy).min(0.) - rad.min(r.w / 2.).min(r.h / 2.)
}
fn round(r: &Rect, rad: f32, x: f32, y: f32) -> (f32, f32) {
    let rad = rad.min(r.w / 2.).min(r.h / 2.);
    let (cx, cy) = r.mid();
    ((x - cx).abs() - (r.w / 2. - rad), (y - cy).abs() - (r.h / 2. - rad))
}
/// Which way is out, at a point near the edge.
fn outward(r: &Rect, rad: f32, x: f32, y: f32) -> (f32, f32) {
    let (qx, qy) = round(r, rad, x, y);
    let (cx, cy) = r.mid();
    let (nx, ny) = if qx > 0. && qy > 0. {
        let l = qx.hypot(qy).max(1e-4);
        (qx / l, qy / l)
    } else if qx > qy {
        (1., 0.)
    } else {
        (0., 1.)
    };
    (nx * (x - cx).signum(), ny * (y - cy).signum())
}
/// How much of a blurred edge is left `d` pixels outside it (the shadow's own falling off).
fn fall(d: f32, sigma: f32) -> f32 {
    if sigma < 0.3 {
        return (0.5 - d).clamp(0., 1.);
    }
    // a smooth step over the part of a bell that can be seen
    let t = (0.5 - d / (sigma * 4.4)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// `c` laid over `dst`, `a` of 256.
#[inline(always)]
fn mix(dst: u32, c: u32, a: u32) -> u32 {
    let (c, b) = (c | 0xFF00_0000, 256 - a);
    let rb = ((c & 0xFF_00FF) * a + (dst & 0xFF_00FF) * b) >> 8 & 0xFF_00FF;
    let ag = ((c >> 8 & 0xFF_00FF) * a + (dst >> 8 & 0xFF_00FF) * b) & 0xFF00_FF00;
    rb | ag
}
#[inline(always)]
fn share(cov: f32, alpha: f32) -> u32 {
    (cov * alpha * 256. + 0.5) as u32
}

/// A picture of its own.
#[derive(Clone, PartialEq, Debug)]
pub struct Pic {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

impl Pic {
    pub fn new(w: i32, h: i32) -> Pic {
        let (w, h) = (w.max(1), h.max(1));
        Pic { w, h, px: vec![0; w as usize * h as usize] }
    }
    pub fn rect(&self) -> Rect {
        Rect::new(0., 0., self.w as f32, self.h as f32)
    }
    pub fn canvas(&mut self) -> Canvas<'_> {
        Canvas::new(self.w, self.h, &mut self.px)
    }
    /// The pixel there, or the nearest one when there is none.
    pub fn at(&self, x: i32, y: i32) -> u32 {
        self.px[y.clamp(0, self.h - 1) as usize * self.w as usize + x.clamp(0, self.w - 1) as usize]
    }
    /// The part inside `r`, kept inside the picture; `None` when nothing is left.
    pub fn crop(&self, r: &Rect) -> Option<Pic> {
        let c = r.cut(&self.rect());
        let (x0, y0, x1, y1) = (c.x.floor() as i32, c.y.floor() as i32, c.right().ceil() as i32, c.bottom().ceil() as i32);
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let mut px = Vec::with_capacity(((x1 - x0) * (y1 - y0)) as usize);
        for y in y0..y1 {
            let o = y as usize * self.w as usize;
            px.extend_from_slice(&self.px[o + x0 as usize..o + x1 as usize]);
        }
        Some(Pic { w: x1 - x0, h: y1 - y0, px })
    }
    /// The same picture in another size: smaller by the mean of what falls together, larger smoothly.
    pub fn scaled(&self, w: i32, h: i32) -> Pic {
        let (w, h) = (w.max(1), h.max(1));
        if (w, h) == (self.w, self.h) {
            return self.clone();
        }
        // across first, then down; each way by the weights of the pixels that touch
        let wide = run(&self.px, self.w as usize, self.h as usize, w as usize);
        let turned = turn(&wide, w as usize, self.h as usize);
        let tall = run(&turned, self.h as usize, w as usize, h as usize);
        Pic { w, h, px: turn(&tall, h as usize, w as usize) }
    }
    fn blur(&mut self, radius: i32) {
        if radius < 1 {
            return;
        }
        let (w, h) = (self.w as usize, self.h as usize);
        for _ in 0..3 {
            soften(&mut self.px, w, radius as usize);
            let mut t = turn(&self.px, w, h);
            soften(&mut t, h, radius as usize);
            self.px = turn(&t, h, w);
        }
    }
    /// Between the pixels around a point.
    fn smooth(&self, x: f32, y: f32) -> [f32; 3] {
        let (x, y) = (x - 0.5, y - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let at = |dx: i32, dy: i32| self.at(x0 as i32 + dx, y0 as i32 + dy);
        let (a, b, c, d) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
        [16, 8, 0].map(|s| {
            let v = |p: u32| (p >> s & 255) as f32;
            (v(a) * (1. - fx) + v(b) * fx) * (1. - fy) + (v(c) * (1. - fx) + v(d) * fx) * fy
        })
    }
}

/// Rows of `w` pixels made `nw` wide.
fn run(px: &[u32], w: usize, h: usize, nw: usize) -> Vec<u32> {
    let k = w as f32 / nw as f32;
    // which pixels each new one is made of, and how much of each (of 4096)
    let mut parts: Vec<(usize, Vec<u32>)> = Vec::with_capacity(nw);
    for x in 0..nw {
        let (c, reach) = ((x as f32 + 0.5) * k - 0.5, k.max(1.));
        let from = (c - reach).ceil().max(0.) as usize;
        let to = ((c + reach).floor() as usize).min(w - 1);
        let ws: Vec<f32> = (from..=to.max(from)).map(|i| (1. - (i as f32 - c).abs() / reach).max(0.)).collect();
        let sum: f32 = ws.iter().sum::<f32>().max(1e-6);
        let mut ws: Vec<u32> = ws.iter().map(|v| (v / sum * 4096.) as u32).collect();
        // what rounding lost goes to the heaviest, so a plain colour stays itself
        let lost = 4096 - ws.iter().sum::<u32>();
        let top = (0..ws.len()).max_by_key(|&i| ws[i]).unwrap_or(0);
        ws[top] += lost;
        parts.push((from, ws));
    }
    let mut out = Vec::with_capacity(nw * h);
    for row in px.chunks_exact(w) {
        for (from, ws) in &parts {
            let (mut a, mut r, mut g, mut b) = (0u32, 0u32, 0u32, 0u32);
            for (p, w) in row[*from..].iter().zip(ws) {
                a += (p >> 24) * w;
                r += (p >> 16 & 255) * w;
                g += (p >> 8 & 255) * w;
                b += (p & 255) * w;
            }
            let v = |c: u32| (c + 2048) >> 12;
            out.push(v(a) << 24 | v(r) << 16 | v(g) << 8 | v(b));
        }
    }
    out
}
/// Rows become columns.
fn turn(px: &[u32], w: usize, h: usize) -> Vec<u32> {
    let mut out = vec![0; px.len()];
    const B: usize = 32; // in blocks, so neither side jumps about in memory
    for y0 in (0..h).step_by(B) {
        for x0 in (0..w).step_by(B) {
            for y in y0..(y0 + B).min(h) {
                for x in x0..(x0 + B).min(w) {
                    out[x * h + y] = px[y * w + x];
                }
            }
        }
    }
    out
}
/// Each pixel becomes the mean of those within `r` of it, along the row.
fn soften(px: &mut [u32], w: usize, r: usize) {
    let n = (2 * r + 1) as u32;
    let mut old = vec![0u32; w];
    for row in px.chunks_exact_mut(w) {
        old.copy_from_slice(row);
        let at = |i: isize| old[i.clamp(0, w as isize - 1) as usize];
        let mut s = [0u32; 4];
        let part = |p: u32| [p >> 24, p >> 16 & 255, p >> 8 & 255, p & 255];
        for i in -(r as isize)..=r as isize {
            let p = part(at(i));
            (0..4).for_each(|k| s[k] += p[k]);
        }
        for (x, out) in row.iter_mut().enumerate() {
            let v = s.map(|c| c / n);
            *out = v[0] << 24 | v[1] << 16 | v[2] << 8 | v[3];
            let (inn, off) = (part(at(x as isize + r as isize + 1)), part(at(x as isize - r as isize)));
            (0..4).for_each(|k| s[k] = s[k] + inn[k] - off[k]);
        }
    }
}

/// Words or a sign as how much of each pixel they cover.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Mask {
    pub w: i32,
    pub h: i32,
    pub a: Vec<u8>,
}

/// What light does to a pane: how clear it is, how far what is behind it is blurred, how bright its rim.
#[derive(Clone, Copy, Debug)]
pub struct Pane {
    pub tint: Color,
    /// How much of what is behind shows, 0…1.
    pub clear: f32,
    pub blur: f32,
    pub rim: Color,
    pub shade: Color,
    /// Where shade falls.
    pub fall: (f32, f32),
}

impl Pane {
    /// Glass of the look everyone wears: never so clear that the words on it could be lost.
    pub fn of(l: &Look) -> Pane {
        let clear = if l.tokens.light { (l.finish.clear as f32).clamp(0.12, 0.28) } else { (l.finish.clear as f32).clamp(0.16, 0.28) };
        Pane { tint: l.tokens.float, clear, blur: (l.finish.blur as f32 * 0.5).clamp(6., 24.), rim: l.tokens.rim, shade: l.tokens.rim_shade, fall: (l.fall.0 as f32, l.fall.1 as f32) }
    }
}

/// Somewhere to paint, and the part of it that is being painted.
pub struct Canvas<'a> {
    pub w: i32,
    pub h: i32,
    pub px: &'a mut [u32],
    clip: [i32; 4],
}

impl<'a> Canvas<'a> {
    pub fn new(w: i32, h: i32, px: &'a mut [u32]) -> Canvas<'a> {
        assert!(px.len() >= w as usize * h as usize);
        Canvas { w, h, px, clip: [0, 0, w, h] }
    }
    /// Nothing outside `r` is touched from here on.
    pub fn clip(&mut self, r: &Rect) {
        self.clip = whole(r, [0, 0, self.w, self.h]);
    }
    pub fn clipped(&self) -> Rect {
        let [a, b, c, d] = self.clip;
        Rect::new(a as f32, b as f32, (c - a) as f32, (d - b) as f32)
    }
    fn row(&mut self, y: i32, x0: i32, x1: i32) -> &mut [u32] {
        let o = y as usize * self.w as usize;
        &mut self.px[o + x0 as usize..o + x1 as usize]
    }
    /// Runs over the pixels of `r` that may be painted; `f` gets the middle of each.
    fn each(&mut self, r: &Rect, mut f: impl FnMut(f32, f32, &mut u32)) {
        let [x0, y0, x1, y1] = whole(r, self.clip);
        for y in y0..y1 {
            for (i, p) in self.row(y, x0, x1).iter_mut().enumerate() {
                f((x0 + i as i32) as f32 + 0.5, y as f32 + 0.5, p);
            }
        }
    }

    /// The same, but nothing in `hole`: the middle of a large shape, where nothing would change.
    fn around(&mut self, r: &Rect, hole: &Rect, mut f: impl FnMut(f32, f32, &mut u32)) {
        let [x0, y0, x1, y1] = whole(r, self.clip);
        let (h0, h1) = (hole.x.ceil() as i32, hole.right().floor() as i32);
        for y in y0..y1 {
            let mid = y as f32 + 0.5;
            let open = h1 > h0 && mid > hole.y && mid < hole.bottom();
            let parts = if open { [(x0, h0.clamp(x0, x1)), (h1.clamp(x0, x1), x1)] } else { [(x0, x1), (x1, x1)] };
            for (a, b) in parts {
                for (i, p) in self.row(y, a, b).iter_mut().enumerate() {
                    f((a + i as i32) as f32 + 0.5, mid, p);
                }
            }
        }
    }
    pub fn clear(&mut self) {
        let [x0, y0, x1, y1] = self.clip;
        for y in y0..y1 {
            self.row(y, x0, x1).fill(0);
        }
    }
    /// The same part of `pic`, darkened so that `light` of 256 is left of it.
    pub fn dimmed(&mut self, pic: &Pic, light: u32) {
        let [x0, y0, x1, y1] = [self.clip[0], self.clip[1], self.clip[2].min(pic.w), self.clip[3].min(pic.h)];
        for y in y0..y1 {
            let o = y as usize * pic.w as usize;
            let from = &pic.px[o + x0 as usize..o + x1.max(x0) as usize];
            let to = self.row(y, x0, x1.max(x0));
            if light >= 256 {
                to.copy_from_slice(from);
                continue;
            }
            for (t, f) in to.iter_mut().zip(from) {
                *t = 0xFF00_0000 | ((((f & 0xFF_00FF) * light) >> 8) & 0xFF_00FF) | ((((f & 0xFF00) * light) >> 8) & 0xFF00);
            }
        }
    }
    /// `pic` as it was, where the rounded rectangle is; `k` of it (0…1).
    pub fn reveal(&mut self, pic: &Pic, r: &Rect, rad: f32, k: f32) {
        let all = whole(r, [self.clip[0], self.clip[1], self.clip[2].min(pic.w), self.clip[3].min(pic.h)]);
        let [x0, y0, x1, y1] = all;
        let plain = r.grow(-(rad.max(1.)));
        for y in y0..y1 {
            let o = y as usize * pic.w as usize;
            let from = &pic.px[o + x0 as usize..o + x1 as usize];
            let mid = y as f32 + 0.5;
            let to = self.row(y, x0, x1);
            let soft = |t: &mut u32, f: u32, x: i32| {
                let c = (0.5 - edge(r, rad, x as f32 + 0.5, mid)).clamp(0., 1.);
                *t = mix(*t, f, share(c, k));
            };
            // away from the rim all of a row is inside, and needs no measuring
            let (a, b) = if mid > plain.y && mid < plain.bottom() { ((plain.x.ceil() as i32).clamp(x0, x1), (plain.right().floor() as i32).clamp(x0, x1)) } else { (x1, x1) };
            let (a, b) = (a, b.max(a));
            let (i, j) = ((a - x0) as usize, (b - x0) as usize);
            for x in (x0..a).chain(b..x1) {
                let n = (x - x0) as usize;
                soft(&mut to[n], from[n], x);
            }
            if k >= 1. {
                to[i..j].copy_from_slice(&from[i..j]);
            } else {
                let s = share(1., k);
                for (t, f) in to[i..j].iter_mut().zip(&from[i..j]) {
                    *t = mix(*t, *f, s);
                }
            }
        }
    }
    pub fn fill(&mut self, r: &Rect, rad: f32, c: Color) {
        let (rgb, a) = (c.rgb(), c.alpha());
        self.each(r, |x, y, p| {
            let cov = (0.5 - edge(r, rad, x, y)).clamp(0., 1.);
            *p = mix(*p, rgb, share(cov, a));
        });
    }
    /// A line of `w` pixels along the edge, inside it.
    pub fn ring(&mut self, r: &Rect, rad: f32, w: f32, c: Color) {
        let (rgb, a) = (c.rgb(), c.alpha());
        let hole = r.grow(-w - rad.max(1.));
        self.around(r, &hole, |x, y, p| {
            let d = edge(r, rad, x, y);
            let cov = (0.5 - d).clamp(0., 1.) * (d + w + 0.5).clamp(0., 1.);
            *p = mix(*p, rgb, share(cov, a));
        });
    }
    /// The shadows of a relief. Those outside never darken the shape itself, so it may be glass.
    pub fn relief(&mut self, r: &Rect, rad: f32, shades: &[Shade], k: f32) {
        for s in shades {
            let (rgb, a, sigma) = (s.color.rgb(), s.color.alpha(), s.blur as f32 * k / 2.);
            let o = r.moved(s.x as f32 * k, s.y as f32 * k);
            if s.inset {
                let calm = o.grow(-(sigma * 2.3 + 1.).max(rad)).cut(&r.grow(-rad.max(1.)));
                self.around(r, &calm, |x, y, p| {
                    let cov = (0.5 - edge(r, rad, x, y)).clamp(0., 1.) * (1. - fall(edge(&o, rad, x, y), sigma));
                    *p = mix(*p, rgb, share(cov, a));
                });
            } else {
                self.around(&o.grow(sigma * 2.3 + 1.), &r.grow(-rad.max(1.)), |x, y, p| {
                    let out = (0.5 + edge(r, rad, x, y)).clamp(0., 1.);
                    if out > 0. {
                        *p = mix(*p, rgb, share(out * fall(edge(&o, rad, x, y), sigma), a));
                    }
                });
            }
        }
    }
    /// A pane of liquid glass: what is behind it blurred and tinted, bent at the rim the way a thick
    /// edge bends it, and lit from one side. `behind` is the picture it lies on, `at` where this
    /// canvas' corner is on it.
    #[allow(clippy::too_many_arguments)]
    pub fn glass(&mut self, r: &Rect, rad: f32, g: &Pane, behind: &Pic, at: (f32, f32), k: f32, alpha: f32) {
        const S: i32 = 4;
        // blurred once, small: a quarter of the size is all a blur keeps
        let seen = r.moved(at.0, at.1).grow(g.blur * 2. * k + 18. * k);
        let Some(part) = behind.crop(&seen) else { return };
        let from = seen.cut(&behind.rect());
        let mut back = part.scaled((part.w / S).max(1), (part.h / S).max(1));
        back.blur((g.blur * k / S as f32 / 1.6).round() as i32);
        let (kx, ky) = (back.w as f32 / part.w as f32, back.h as f32 / part.h as f32);
        let (ox, oy) = (from.x.floor() - at.0, from.y.floor() - at.1);
        let tint = [16, 8, 0].map(|s| (g.tint.rgb() >> s & 255) as f32);
        let pale = tint.iter().sum::<f32>() > 382.;
        let (zone, pull) = (14. * k, 20. * k);
        self.each(r, |x, y, p| {
            let d = edge(r, rad, x, y);
            let cov = (0.5 - d).clamp(0., 1.);
            if cov <= 0. {
                return;
            }
            let (nx, ny) = outward(r, rad, x, y);
            let b = (1. + d / zone).clamp(0., 1.);
            let bend = b * b * pull;
            // its colour comes through, its glare does not: words on the pane stay readable
            let s = back.smooth((x - nx * bend - ox) * kx, (y - ny * bend - oy) * ky).map(|v| if pale { 255. - (255. - v) * 0.5 } else { v * 0.5 });
            // the rim gathers light: a little clearer than the middle
            let clear = g.clear * (1. + 0.5 * b * b);
            let mut c = [0, 1, 2].map(|i| s[i] * clear + tint[i] * (1. - clear));
            let toward = -(nx * g.fall.0 + ny * g.fall.1);
            let line = (1.4 * k + d).clamp(0., 1.2 * k) / (1.2 * k) * (if d > -1.4 * k { 1. } else { 0. });
            let lit = g.rim.alpha() * (0.3 + 0.7 * toward.max(0.)) * line + g.rim.alpha() * 0.16 * b * b * toward.max(0.);
            let dark = g.shade.alpha() * 0.6 * (-toward).max(0.) * line;
            c = c.map(|v| v + (255. - v) * lit.min(1.) - v * dark.min(1.));
            let rgb = (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32;
            *p = mix(*p, rgb, share(cov, alpha));
        });
    }
    /// Lines with round ends, each `(x0, y0, x1, y1)`; where they meet nothing is painted twice.
    pub fn strokes(&mut self, lines: &[[f32; 4]], w: f32, c: Color) {
        let Some(first) = lines.first() else { return };
        let mut r = Rect::span((first[0], first[1]), (first[2], first[3]));
        for l in lines {
            let o = Rect::span((l[0], l[1]), (l[2], l[3]));
            let (x, y) = (r.x.min(o.x), r.y.min(o.y));
            r = Rect { x, y, w: r.right().max(o.right()) - x, h: r.bottom().max(o.bottom()) - y };
        }
        let (rgb, a) = (c.rgb(), c.alpha());
        self.each(&r.grow(w / 2. + 1.), |x, y, p| {
            let d = lines.iter().map(|l| near(l, x, y)).fold(f32::MAX, f32::min);
            *p = mix(*p, rgb, share((w / 2. + 0.5 - d).clamp(0., 1.), a));
        });
    }
    pub fn mask(&mut self, m: &Mask, x: f32, y: f32, c: Color) {
        let (x, y) = (x.round() as i32, y.round() as i32);
        let (rgb, a) = (c.rgb(), c.alpha());
        let [x0, y0, x1, y1] = whole(&Rect::new(x as f32, y as f32, m.w as f32, m.h as f32), self.clip);
        for py in y0..y1 {
            let o = ((py - y) * m.w + x0 - x) as usize;
            for (p, v) in self.row(py, x0, x1).iter_mut().zip(&m.a[o..]) {
                if *v != 0 {
                    *p = mix(*p, rgb, share(*v as f32 / 255., a));
                }
            }
        }
    }
    /// `pic` (opaque) with its corner at `x`, `y`, inside a rounded rectangle.
    pub fn picture(&mut self, pic: &Pic, r: &Rect, rad: f32, alpha: f32) {
        let (ox, oy) = (r.x.round() as i32, r.y.round() as i32);
        let r = Rect::new(ox as f32, oy as f32, pic.w as f32, pic.h as f32);
        self.each(&r, |x, y, p| {
            let cov = (0.5 - edge(&r, rad, x, y)).clamp(0., 1.);
            *p = mix(*p, pic.at(x as i32 - ox, y as i32 - oy), share(cov, alpha));
        });
    }
}

fn whole(r: &Rect, in_: [i32; 4]) -> [i32; 4] {
    let (x0, y0) = ((r.x.floor() as i32).clamp(in_[0], in_[2]), (r.y.floor() as i32).clamp(in_[1], in_[3]));
    [x0, y0, (r.right().ceil() as i32).clamp(x0, in_[2]), (r.bottom().ceil() as i32).clamp(y0, in_[3])]
}
fn near(l: &[f32; 4], x: f32, y: f32) -> f32 {
    let (vx, vy) = (l[2] - l[0], l[3] - l[1]);
    let t = (((x - l[0]) * vx + (y - l[1]) * vy) / (vx * vx + vy * vy).max(1e-6)).clamp(0., 1.);
    (x - l[0] - t * vx).hypot(y - l[1] - t * vy)
}

/// A sign drawn on a 24 by 24 field: lines, parts of circles, and what of it is red.
#[derive(Clone, Copy, Debug)]
pub enum Mark {
    /// A line through these points.
    Line(&'static [(f32, f32)]),
    /// Middle, radius, from where to where in degrees round like a clock, 0 the top.
    Arc(f32, f32, f32, f32, f32),
    /// The same two, in the colour of the part that matters.
    Red(&'static [(f32, f32)]),
    RedArc(f32, f32, f32, f32, f32),
}

impl Canvas<'_> {
    /// A sign in a square of `size` with its corner at `x`, `y`.
    #[allow(clippy::too_many_arguments)]
    pub fn sign(&mut self, marks: &[Mark], x: f32, y: f32, size: f32, w: f32, ink: Color, red: Color) {
        let k = size / 24.;
        let (mut plain, mut hot) = (Vec::new(), Vec::new());
        for m in marks {
            let (to, pts): (&mut Vec<[f32; 4]>, Vec<(f32, f32)>) = match *m {
                Mark::Line(p) => (&mut plain, p.to_vec()),
                Mark::Red(p) => (&mut hot, p.to_vec()),
                Mark::Arc(cx, cy, r, a, b) => (&mut plain, arc(cx, cy, r, a, b)),
                Mark::RedArc(cx, cy, r, a, b) => (&mut hot, arc(cx, cy, r, a, b)),
            };
            let at = |p: (f32, f32)| (x + p.0 * k, y + p.1 * k);
            if let [one] = pts[..] {
                let p = at(one);
                to.push([p.0, p.1, p.0, p.1]);
            }
            to.extend(pts.windows(2).map(|s| {
                let (a, b) = (at(s[0]), at(s[1]));
                [a.0, a.1, b.0, b.1]
            }));
        }
        self.strokes(&plain, w, ink);
        self.strokes(&hot, w, red);
    }
}
fn arc(cx: f32, cy: f32, r: f32, a: f32, b: f32) -> Vec<(f32, f32)> {
    let n = ((b - a).abs() / 15.).ceil().max(1.) as i32;
    (0..=n)
        .map(|i| {
            let t = (a + (b - a) * i as f32 / n as f32).to_radians();
            (cx + r * t.sin(), cy - r * t.cos())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: u32 = 0xFFFF_FFFF;

    fn plain(w: i32, h: i32, c: u32) -> Pic {
        Pic { w, h, px: vec![c; (w * h) as usize] }
    }

    #[test]
    fn a_shape_is_whole_inside_soft_at_its_edge_and_nowhere_else() {
        let mut p = plain(40, 30, 0xFF00_0000);
        p.canvas().fill(&Rect::new(5., 5., 20., 16.), 6., Color::WHITE);
        assert_eq!(p.at(15, 13), WHITE);
        assert_eq!(p.at(4, 13), 0xFF00_0000);
        assert_eq!(p.at(5, 5), 0xFF00_0000, "the corner is cut off");
        let side = p.px.iter().filter(|c| **c != WHITE && **c != 0xFF00_0000).count();
        assert!((4..40).contains(&side), "{side} pixels of edge");
        // on an empty picture what comes out is premultiplied
        let mut e = Pic::new(8, 8);
        e.canvas().fill(&Rect::new(0., 0., 8., 8.), 0., Color(0xFF00_0080));
        assert_eq!(e.at(4, 4) >> 24, 128);
        assert_eq!(e.at(4, 4) >> 16 & 255, 128);
    }

    #[test]
    fn what_is_chosen_shines_out_of_the_dark() {
        let shot = plain(64, 48, 0xFF80_C0FF);
        let mut out = Pic::new(64, 48);
        let mut c = out.canvas();
        c.dimmed(&shot, 128);
        c.reveal(&shot, &Rect::new(10., 10., 20., 20.), 0., 1.);
        assert_eq!(out.at(0, 0), 0xFF40_607F);
        assert_eq!(out.at(20, 20), 0xFF80_C0FF);
        assert_eq!(out.at(30, 20), 0xFF40_607F);
        // a part being painted leaves the rest alone
        let mut part = Pic::new(64, 48);
        let mut c = part.canvas();
        c.clip(&Rect::new(8., 8., 4., 4.));
        c.dimmed(&shot, 256);
        assert_eq!(part.px.iter().filter(|p| **p != 0).count(), 16);
    }

    #[test]
    fn another_size_keeps_a_colour_and_the_mean() {
        let p = plain(33, 21, 0xFF12_3456);
        for (w, h) in [(7, 5), (66, 43), (33, 10), (1, 1)] {
            let s = p.scaled(w, h);
            assert_eq!((s.w, s.h), (w, h));
            assert!(s.px.iter().all(|c| *c == 0xFF12_3456), "{w}x{h}");
        }
        let mut half = plain(40, 40, 0xFF00_0000);
        half.canvas().fill(&Rect::new(0., 0., 20., 40.), 0., Color::WHITE);
        let s = half.scaled(4, 4);
        assert_eq!((s.at(0, 1) & 255, s.at(3, 1) & 255), (255, 0));
        let one = half.scaled(1, 1).at(0, 0) & 255;
        assert!((120..136).contains(&one), "{one}");
    }

    #[test]
    fn glass_can_always_be_read_on() {
        let mut busy = plain(200, 120, 0xFFFF_FFFF);
        for (i, p) in busy.px.iter_mut().enumerate() {
            if (i / 7) % 2 == 0 {
                *p = 0xFF00_0000;
            }
        }
        for m in crate::Material::ALL {
            let look = crate::Choice { material: m, ..Default::default() }.resolve();
            for ground in [&busy, &plain(200, 120, WHITE), &plain(200, 120, 0xFF00_0000)] {
                let mut out = ground.clone();
                out.canvas().glass(&Rect::new(30., 30., 140., 60.), 16., &Pane::of(&look), ground, (0., 0.), 1., 1.);
                let mid = Color(out.at(100, 60) << 8 | 255);
                let c = look.tokens.ink2.contrast(mid);
                assert!(c >= 4.5, "{m:?}: {c:.1} on {mid}");
                assert_eq!(out.at(10, 10), ground.at(10, 10));
            }
        }
    }

    #[test]
    fn signs_stay_in_their_square() {
        let mut p = Pic::new(40, 40);
        p.canvas().sign(&[Mark::Line(&[(4., 4.), (20., 4.), (20., 20.)]), Mark::RedArc(10., 14., 4., 0., 360.)], 8., 8., 24., 2., Color::WHITE, Color(0xFF00_00FF));
        assert!(p.px.iter().any(|c| *c == WHITE) && p.px.iter().any(|c| *c == 0xFFFF_0000));
        assert_eq!((p.at(2, 2), p.at(38, 38)), (0, 0));
    }

    #[test]
    fn rectangles() {
        let a = Rect::span((10., 20.), (4., 2.));
        assert_eq!(a, Rect::new(4., 2., 6., 18.));
        assert!(a.cut(&Rect::new(50., 0., 5., 5.)).is_empty());
        assert_eq!(a.join(&Rect::default()), a);
        assert_eq!(Rect::new(95., -4., 20., 10.).within(&Rect::new(0., 0., 100., 50.)), Rect::new(80., 0., 20., 10.));
    }
}
