//! Generative wallpapers for the creative sections: every `gen-<style>-<n>`
//! id is a deterministic, one-of-a-kind picture rendered locally, so these
//! sections are full and work offline too.

use crate::render::image::hsv_to_rgb;

/// How many unique pictures each creative section offers.
pub const COUNT: usize = 12000;
/// The creative drawing styles; each one is a different composition, not a
/// recolouring of the same picture.
pub const STYLES: [&str; 14] = [
    "moon", "neon", "ink", "aurora", "fluid", "pixel", "festival",
    "sakura", "cyber", "ocean", "desert", "glass", "retro", "galaxy",
];

/// A 24-bit BMP, understood by WIC's decoder (both for cards and `save_cut`).
pub fn render(id: &str, (w, h): (u32, u32)) -> Vec<u8> {
    let (w, h) = (w.max(16).min(3840), h.max(16).min(2160));
    let rest = id.strip_prefix("gen-").unwrap_or(id);
    let (style, num) = rest.split_once('-').unwrap_or(("moon", "0"));
    let seed = hash(num) ^ hash(style);
    let stride = ((w * 3 + 3) / 4 * 4) as usize;
    let mut out = vec![0u8; 54 + stride * h as usize];
    out[0..2].copy_from_slice(b"BM");
    let size = out.len() as u32;
    out[2..6].copy_from_slice(&size.to_le_bytes());
    out[10..14].copy_from_slice(&54u32.to_le_bytes());
    out[14..18].copy_from_slice(&40u32.to_le_bytes());
    out[18..22].copy_from_slice(&(w as i32).to_le_bytes());
    out[22..26].copy_from_slice(&(-(h as i32)).to_le_bytes());
    out[26..28].copy_from_slice(&1u16.to_le_bytes());
    out[28..30].copy_from_slice(&24u16.to_le_bytes());
    out[34..38].copy_from_slice(&(size - 54).to_le_bytes());
    out[38..42].copy_from_slice(&2835u32.to_le_bytes());
    out[42..46].copy_from_slice(&2835u32.to_le_bytes());

    let p = palette(seed);
    let detail = ((seed >> 13) & 1) == 1;
    // One of eight compositions and one of six signature highlights: pictures
    // of the same style are not the same drawing recoloured.
    let variant = (seed >> 21) % 8;
    let decor = (seed >> 25) % 6;
    for y in 0..h {
        let v = y as f32 / h.max(1) as f32;
        let row = 54 + (h - 1 - y) as usize * stride;
        for x in 0..w {
            let u = x as f32 / w.max(1) as f32;
            let (su, sv) = match variant {
                1 => (1.0 - u, v),
                2 => (u, 1.0 - v),
                3 => (1.0 - u, 1.0 - v),
                4 => ((u - 0.5) * 0.78 + 0.5, (v - 0.5) * 0.78 + 0.5),
                5 => ((u - 0.5) * 1.25 + 0.5, (v - 0.5) * 1.25 + 0.5),
                6 => (u + 0.10 * (v - 0.5), v),
                7 => (v, u),
                _ => (u, v),
            };
            let (su, sv) = (su.clamp(0.0, 1.0), sv.clamp(0.0, 1.0));
            let (r, g, b) = match style {
                "neon" => neon(su, sv, &p, seed),
                "ink" => ink(su, sv, &p, seed),
                "aurora" => aurora(su, sv, &p, seed, detail),
                "fluid" => fluid(su, sv, &p, seed),
                "pixel" => pixel(su, sv, &p, seed, w, h),
                "festival" => festival(su, sv, &p, seed, detail),
                "sakura" => sakura(su, sv, &p, seed),
                "cyber" => cyber(su, sv, &p, seed),
                "ocean" => ocean(su, sv, &p, seed),
                "desert" => desert(su, sv, &p, seed),
                "glass" => glass(su, sv, &p, seed),
                "retro" => retro(su, sv, &p, seed),
                "galaxy" => galaxy(su, sv, &p, seed, detail),
                _ => moon(su, sv, &p, seed, detail),
            };
            // Photographic finish over the flat maths: fine grain, a soft
            // vignette and a little contrast keep a wallpaper from looking
            // like a plastic gradient at full-screen size.
            let mut c = [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0];
            let grain = (noise(u * 311.0, v * 173.0, seed ^ 0x9E37) - 0.5) * 0.045;
            let vignette = 1.0 - 0.20 * (((u - 0.5) * 1.45).powi(2) + ((v - 0.5) * 1.45).powi(2));
            for ch in &mut c {
                let v = ((*ch + grain) * vignette - 0.5) * 1.10 + 0.5;
                *ch = v.clamp(0.0, 1.0);
            }
            let hi = highlight(decor, u, v, seed, &p);
            let (r, g, b) = rgb([c[0] + hi[0], c[1] + hi[1], c[2] + hi[2]]);
            let i = row + x as usize * 3;
            out[i] = b;
            out[i + 1] = g;
            out[i + 2] = r;
        }
    }
    out
}

fn hash(s: &str) -> u64 {
    let mut x = 0xcbf2_9ce4_8422_2325u64;
    for b in s.bytes() {
        x ^= u64::from(b);
        x = x.wrapping_mul(0x1000_0000_01b3);
    }
    x ^= x >> 33;
    x
}

fn palette(seed: u64) -> ([f32; 3], [f32; 3], [f32; 3]) {
    let h = ((seed >> 7) % 360) as f32;
    let to = |hh: f32, s: f32, v: f32| {
        let (r, g, b) = hsv_to_rgb(hh.rem_euclid(360.0), s, v);
        [r, g, b]
    };
    (to(h, 0.68, 0.19), to(h + 32.0, 0.62, 0.62), to(h + 165.0, 0.72, 0.88))
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn byte(c: f32) -> u8 {
    (c.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn rgb(c: [f32; 3]) -> (u8, u8, u8) {
    (byte(c[0]), byte(c[1]), byte(c[2]))
}

fn noise(x: f32, y: f32, seed: u64) -> f32 {
    let n = (x * 127.1 + y * 311.7 + (seed % 997) as f32 * 0.13).sin() * 43758.5453;
    n - n.floor()
}

fn stars(u: f32, v: f32, seed: u64, density: f32) -> f32 {
    let gx = (u * 260.0).floor();
    let gy = (v * 150.0).floor();
    let r = noise(gx, gy, seed);
    if r > 1.0 - density {
        let cx = (u * 260.0 - gx) - 0.5;
        let cy = (v * 150.0 - gy) - 0.5;
        let d = (cx * cx + cy * cy).sqrt();
        (1.0 - d * 5.5).clamp(0.0, 1.0) * (0.4 + 0.6 * noise(gy, gx, seed ^ 9))
    } else {
        0.0
    }
}

/// A crescent moon over layered ridges and a starfield.
fn moon(u: f32, v: f32, p: &([f32; 3], [f32; 3], [f32; 3]), seed: u64, detail: bool) -> (u8, u8, u8) {
    let mut c = mix(p.0, p.1, (v * 0.85).powf(1.3));
    let mx = 0.28 + ((seed >> 3) % 45) as f32 / 100.0;
    let my = 0.22 + ((seed >> 9) % 18) as f32 / 100.0;
    let dx = u - mx;
    let dy = (v - my) * 1.4;
    let d = (dx * dx + dy * dy).sqrt();
    let glow = (-d * 7.0).exp() * 0.38;
    c = mix(c, [0.98, 0.90, 0.72], glow);
    if d < 0.095 {
        let sd = ((dx - 0.038).powi(2) + (dy + 0.016).powi(2)).sqrt();
        if sd > 0.086 {
            c = mix([0.99, 0.95, 0.82], [0.90, 0.86, 0.78], d / 0.095);
        }
    }
    let st = stars(u, v, seed, if detail { 0.012 } else { 0.006 });
    c = [c[0] + st * 0.85, c[1] + st * 0.88, c[2] + st * 0.9];
    for (k, &base) in [0.72f32, 0.81, 0.90].iter().enumerate() {
        let ridge = base + 0.045 * (u * (5.0 + k as f32) + (seed >> (k * 4)) as f32 * 0.1).sin()
            + 0.02 * (u * 19.0 + k as f32 * 2.0).cos();
        if v > ridge {
            let shade = 0.10 + k as f32 * 0.045;
            c = mix(c, [p.0[0] * shade, p.0[1] * shade, p.0[2] * shade], 0.9);
        }
    }
    rgb(c)
}

/// Synthwave horizon, striped sun and a perspective neon grid.
fn neon(u: f32, v: f32, p: &([f32; 3], [f32; 3], [f32; 3]), seed: u64) -> (u8, u8, u8) {
    let hz = 0.54;
    let mut c = mix([0.05, 0.02, 0.12], p.0, v / hz);
    let sx = 0.5 + (((seed >> 4) % 20) as f32 - 10.0) / 100.0;
    let sun = ((u - sx).powi(2) + ((v - 0.42) * 1.55).powi(2)).sqrt();
    if sun < 0.22 {
        let band = ((v - 0.30) * 26.0).fract();
        if v < 0.40 || band > 0.18 + (v - 0.40) * 0.8 {
            c = mix([1.0, 0.52, 0.22], [1.0, 0.22, 0.58], ((v - 0.22) / 0.4).clamp(0.0, 1.0));
        }
    }
    c = [c[0] + (-sun * 5.0).exp() * 0.25, c[1] + (-sun * 5.0).exp() * 0.08, c[2] + (-sun * 5.0).exp() * 0.16];
    if v > hz {
        let t = (v - hz) / (1.0 - hz);
        c = mix([0.07, 0.02, 0.14], [0.02, 0.01, 0.06], t);
        let persp = 1.0 / (t + 0.06);
        let gx = ((u - 0.5) * persp * 2.2).fract();
        let gy = (persp * 1.6).fract();
        let line = if gx < 0.035 || gy < 0.05 { 1.0 } else { 0.0 };
        c = mix(c, p.1, line * (0.35 + 0.5 * t));
        let horizon = (-t * 18.0).exp() * 0.5;
        c = mix(c, p.2, horizon);
    }
    let st = stars(u, v.min(hz), seed, 0.008);
    rgb([c[0] + st * 0.6, c[1] + st * 0.7, c[2] + st * 0.8])
}

/// Rice paper, layered ink mountains, mist and a vermilion seal.
fn ink(u: f32, v: f32, p: &([f32; 3], [f32; 3], [f32; 3]), seed: u64) -> (u8, u8, u8) {
    let paper = [0.93, 0.91, 0.85];
    let grain = (noise(u * 210.0, v * 130.0, seed) - 0.5) * 0.04;
    let mut c = [paper[0] + grain, paper[1] + grain, paper[2] + grain];
    let moon = ((u - 0.72).powi(2) + ((v - 0.22) * 1.4).powi(2)).sqrt();
    if moon < 0.075 {
        c = mix(c, [0.99, 0.97, 0.92], 0.9);
    }
    for k in 0..4 {
        let f = k as f32;
        let ridge = 0.44 + f * 0.12 + 0.09 * (u * (3.4 + f) + (seed >> (k * 3)) as f32 * 0.07).sin()
            + 0.035 * (u * 14.0 + f * 3.0).cos();
        if v > ridge {
            let depth = 0.62 - f * 0.13;
            let mist = (1.0 - ((v - ridge) / 0.18).clamp(0.0, 1.0)) * 0.25;
            let dark = mix([0.09, 0.11, 0.14], p.0, 0.35);
            c = mix(c, mix(dark, paper, mist), depth);
        }
    }
    // Vermilion seal in the lower right.
    if (0.84..0.89).contains(&u) && (0.78..0.86).contains(&v) {
        c = [0.72, 0.16, 0.12];
    }
    rgb(c)
}

/// Flowing aurora curtains on a starry night sky.
fn aurora(u: f32, v: f32, p: &([f32; 3], [f32; 3], [f32; 3]), seed: u64, detail: bool) -> (u8, u8, u8) {
    let mut c = mix([0.015, 0.03, 0.09], [0.03, 0.08, 0.15], v);
    c = [c[0] + stars(u, v, seed, if detail { 0.011 } else { 0.006 }) * 0.9,
         c[1] + stars(u, v, seed, if detail { 0.011 } else { 0.006 }) * 0.95,
         c[2] + stars(u, v, seed, if detail { 0.011 } else { 0.006 })];
    for k in 0..3 {
        let f = k as f32;
        let wave = 0.30 + f * 0.09 + 0.09 * (u * 4.2 + f * 2.1 + (seed >> 6) as f32 * 0.01).sin()
            + 0.04 * (u * 11.0 - f).cos();
        let ribbon = (-((v - wave) / 0.075).powi(2)).exp() * (0.55 + 0.45 * (u * 6.0 + f).sin().abs());
        let col = if k == 0 { [0.22, 0.95, 0.62] } else if k == 1 { p.2 } else { p.1 };
        c = [c[0] + ribbon * col[0] * 0.7, c[1] + ribbon * col[1] * 0.7, c[2] + ribbon * col[2] * 0.7];
    }
    if v > 0.86 {
        c = mix(c, [0.02, 0.03, 0.06], (v - 0.86) / 0.14);
    }
    rgb(c)
}

/// Domain-warped gradient mesh (liquid glass / fluid colour).
fn fluid(u: f32, v: f32, p: &([f32; 3], [f32; 3], [f32; 3]), seed: u64) -> (u8, u8, u8) {
    let a = (seed % 628) as f32 / 100.0;
    let wu = u + 0.09 * (v * 5.0 + a).sin() + 0.04 * (v * 13.0 - a).cos();
    let wv = v + 0.09 * (u * 5.0 - a).cos() + 0.04 * (u * 11.0 + a).sin();
    let blob = |cx: f32, cy: f32, r: f32| (-(((wu - cx).powi(2) + (wv - cy).powi(2)) / r)).exp();
    let b1 = blob(0.25, 0.30, 0.22);
    let b2 = blob(0.78, 0.24, 0.18);
    let b3 = blob(0.55, 0.78, 0.25);
    let b4 = blob(0.12, 0.85, 0.16);
    let mut c = mix(p.0, p.1, (b1 + b3).clamp(0.0, 1.0));
    c = mix(c, p.2, (b2 + b4).clamp(0.0, 1.0));
    let sheen = ((wu * 7.0 + wv * 5.0 + a).sin() * 0.5 + 0.5).powf(6.0) * 0.12;
    rgb([c[0] + sheen, c[1] + sheen, c[2] + sheen])
}

/// Retro pixel sunset and skyline, drawn in coarse blocks.
fn pixel(u: f32, v: f32, p: &([f32; 3], [f32; 3], [f32; 3]), seed: u64, w: u32, h: u32) -> (u8, u8, u8) {
    let (bx, by) = ((u * 96.0).floor(), (v * 54.0).floor());
    let (u, v) = ((bx + 0.5) / 96.0, (by + 0.5) / 54.0);
    let dither = if ((bx as u64 + by as u64) & 1) == 0 { 0.03 } else { -0.03 };
    let mut c = mix(p.1, [0.99, 0.42, 0.30], (v * 1.6).clamp(0.0, 1.0));
    c = mix(c, p.0, (v * 0.6).clamp(0.0, 1.0) * 0.35);
    let sun = ((u - 0.52).powi(2) + ((v - 0.36) * 1.7).powi(2)).sqrt();
    if sun < 0.17 {
        c = [1.0, 0.86, 0.42];
    }
    let hz = 0.70;
    if v > hz {
        let col = (u * 40.0).floor();
        let bh = 0.05 + 0.20 * noise(col, 1.0, seed);
        if v > 1.0 - bh {
            let lit = noise(col, (v * 54.0).floor(), seed ^ 0x55) > 0.72 && (bx as u64 % 2 == 0);
            c = if lit { [0.98, 0.85, 0.36] } else { [0.06, 0.04, 0.12] };
        } else {
            c = mix([0.10, 0.05, 0.18], [0.03, 0.02, 0.08], (v - hz) / 0.3);
        }
    }
    let _ = (w, h);
    rgb([c[0] + dither, c[1] + dither, c[2] + dither])
}

/// Lanterns and fireworks over a festive night.
fn festival(u: f32, v: f32, p: &([f32; 3], [f32; 3], [f32; 3]), seed: u64, detail: bool) -> (u8, u8, u8) {
    let mut c = mix([0.12, 0.02, 0.07], p.0, v * 0.8);
    let glow = (-(u - 0.5).powi(2) * 3.0 - (v - 0.65).powi(2) * 3.0).exp();
    c = mix(c, p.1, glow * 0.5);
    // Firework burst.
    let fx = 0.3 + ((seed >> 4) % 40) as f32 / 100.0;
    let fy = 0.28 + ((seed >> 10) % 14) as f32 / 100.0;
    let ang = (v - fy).atan2(u - fx);
    let rad = ((u - fx).powi(2) + (v - fy).powi(2)).sqrt();
    let rays = (ang * (12.0 + ((seed >> 2) % 8) as f32)).sin().abs();
    if rad < 0.22 && rays > 0.94 {
        let spark = (1.0 - rad / 0.22) * (rays - 0.94) / 0.06;
        c = [c[0] + spark * 0.9, c[1] + spark * 0.75, c[2] + spark * 0.35];
    }
    // Hanging lanterns.
    for k in 0..5 {
        let lx = 0.12 + k as f32 * 0.19 + 0.025 * ((seed >> (k * 3)) % 7) as f32;
        let ly = 0.55 + 0.09 * ((seed >> (k * 5)) % 5) as f32;
        let d = ((u - lx) * 1.25).powi(2) + (v - ly).powi(2);
        if d < 0.0028 {
            c = mix([1.0, 0.28, 0.16], [1.0, 0.82, 0.36], 1.0 - d / 0.0028);
        } else if d < 0.011 {
            c = [c[0] + 0.14, c[1] + 0.05, c[2] + 0.02];
        }
    }
    let st = stars(u, v, seed, if detail { 0.009 } else { 0.005 });
    rgb([c[0] + st * 0.6, c[1] + st * 0.5, c[2] + st * 0.4])
}

/// Japanese spring: Mt Fuji, a torii, and petals drifting across a pale sky.
fn sakura(u: f32, v: f32, p: &([f32; 3], [f32; 3], [f32; 3]), seed: u64) -> (u8, u8, u8) {
    let mut c = mix([0.99, 0.88, 0.91], [0.74, 0.85, 0.96], (v * 1.2).min(1.0));
    let sun = ((u - 0.70).powi(2) + ((v - 0.24) * 1.35).powi(2)).sqrt();
    c = mix(c, [1.0, 0.95, 0.86], (-sun * 7.0).exp() * 0.65);
    let ridge = 0.76 - (u - 0.28).abs() * 1.45;
    if v > ridge {
        c = mix([0.42, 0.38, 0.55], [0.22, 0.20, 0.35], ((v - ridge) * 3.0).clamp(0.0, 1.0));
        if v < ridge + 0.055 {
            c = mix(c, [0.98, 0.95, 0.96], 0.85);
        }
    }
    // A vermilion torii on the right.
    if (0.80..0.90).contains(&u) && (0.62..0.84).contains(&v)
        || (0.77..0.93).contains(&u) && (0.62..0.655).contains(&v)
    {
        c = [0.76, 0.16, 0.18];
    }
    for k in 0..14 {
        let px = noise(k as f32, 1.0, seed);
        let py = noise(k as f32, 2.0, seed ^ 0x33);
        let d = ((u - px) * 1.7).powi(2) + (v - py).powi(2);
        if d < 0.00012 {
            c = mix(c, [1.0, 0.72, 0.82], 0.9);
        }
    }
    rgb([c[0] * 0.97 + p.2[0] * 0.03, c[1], c[2]])
}

/// Rainy cyberpunk skyline with lit windows and neon signs.
fn cyber(u: f32, v: f32, p: &([f32; 3], [f32; 3], [f32; 3]), seed: u64) -> (u8, u8, u8) {
    let mut c = mix([0.03, 0.02, 0.11], [0.12, 0.04, 0.22], v);
    let col = (u * 28.0).floor();
    let bh = 0.22 + 0.52 * noise(col, 3.0, seed);
    if v > 1.0 - bh {
        c = mix([0.045, 0.03, 0.10], [0.09, 0.05, 0.17], v);
        let wx = (u * 140.0).fract();
        let wy = (v * 90.0).fract();
        if wx < 0.52 && wy < 0.44 && noise(col, (v * 90.0).floor(), seed ^ 7) > 0.68 {
            c = mix(c, p.2, 0.85);
        }
        if (u * 28.0).fract() < 0.045 && (0.28..0.82).contains(&v) {
            c = mix(c, p.1, 0.8);
        }
    }
    let rain = (u * 150.0 + v * 22.0).fract();
    if rain < 0.012 {
        c = [c[0] + 0.10, c[1] + 0.13, c[2] + 0.18];
    }
    rgb(c)
}

/// Deep ocean with light shafts, caustics and rising bubbles.
fn ocean(u: f32, v: f32, p: &([f32; 3], [f32; 3], [f32; 3]), seed: u64) -> (u8, u8, u8) {
    let mut c = mix([0.04, 0.32, 0.48], [0.01, 0.04, 0.15], v.powf(0.8));
    let shaft = (u * 7.0 + (seed % 17) as f32).sin().abs().powf(9.0) * (1.0 - v) * 0.42;
    c = [c[0] + shaft * 0.55, c[1] + shaft * 0.85, c[2] + shaft * 0.98];
    let wave = (u * 18.0 + v * 6.0 + (seed % 31) as f32).sin() * 0.5 + 0.5;
    if v < 0.22 {
        c = mix(c, p.2, wave * (0.22 - v) * 0.9);
    }
    for k in 0..9 {
        let bx = noise(k as f32, 5.0, seed);
        let by = noise(k as f32, 6.0, seed ^ 0x71).max(0.08);
        let r = 0.003 + (k % 3) as f32 * 0.0016;
        let d = ((u - bx) * 1.7).powi(2) + (v - by).powi(2);
        if d < r && d > r * 0.55 {
            c = mix(c, [0.72, 0.94, 0.98], 0.65);
        }
    }
    rgb(c)
}

/// Warm dunes under a low sun, settling into a violet dusk.
fn desert(u: f32, v: f32, p: &([f32; 3], [f32; 3], [f32; 3]), seed: u64) -> (u8, u8, u8) {
    let mut c = mix([0.99, 0.78, 0.48], [0.42, 0.24, 0.38], (v * 1.35).min(1.0));
    let sun = ((u - 0.66).powi(2) + ((v - 0.30) * 1.6).powi(2)).sqrt();
    if sun < 0.14 {
        c = mix(c, [1.0, 0.96, 0.74], 0.92);
    }
    c = [c[0] + (-sun * 4.0).exp() * 0.22, c[1] + (-sun * 4.0).exp() * 0.12, c[2]];
    for k in 0..4 {
        let f = k as f32;
        let ridge = 0.52 + f * 0.12 + 0.055 * (u * (3.0 + f) + (seed >> (k * 3)) as f32 * 0.08).sin();
        if v > ridge {
            let tone = [0.86 - f * 0.13 + p.0[0] * 0.10, 0.55 - f * 0.08, 0.34 + f * 0.06];
            c = mix(c, tone, 0.93);
        }
    }
    rgb(c)
}

/// Overlapping translucent glass shapes with bright rims.
fn glass(u: f32, v: f32, p: &([f32; 3], [f32; 3], [f32; 3]), seed: u64) -> (u8, u8, u8) {
    let mut c = mix(p.0, p.1, (u * 0.4 + v * 0.6).clamp(0.0, 1.0) * 0.8 + 0.1);
    for k in 0..6 {
        let f = k as f32;
        let cx = 0.14 + 0.15 * f + noise(f, 3.0, seed) * 0.10;
        let cy = 0.22 + 0.52 * noise(f, 8.0, seed ^ 5);
        let r = 0.13 + 0.11 * noise(f, 11.0, seed ^ 9);
        let d = ((u - cx) * 1.7).powi(2) + (v - cy).powi(2);
        let edge = d.sqrt();
        if edge < r {
            let col = if k % 2 == 0 { p.2 } else { [0.96, 0.97, 1.0] };
            c = mix(c, col, 0.30);
            if r - edge < 0.008 {
                c = mix(c, [1.0, 1.0, 1.0], 0.65);
            }
        }
    }
    rgb(c)
}

/// Retro pop-art: bold stripes, a big disc and a halftone dot grid.
fn retro(u: f32, v: f32, p: &([f32; 3], [f32; 3], [f32; 3]), seed: u64) -> (u8, u8, u8) {
    let mut c: [f32; 3] = [0.97, 0.92, 0.80];
    if (u * 24.0).fract() < 0.32 && v > 0.72 {
        c = p.1;
    }
    let disc = ((u - 0.62).powi(2) + ((v - 0.42) * 1.7).powi(2)).sqrt();
    if disc < 0.27 {
        c = p.2;
    }
    let gx = (u * 46.0).fract() - 0.5;
    let gy = (v * 26.0).fract() - 0.5;
    if (gx * gx + gy * gy) < 0.09 && noise((u * 46.0).floor(), (v * 26.0).floor(), seed) > 0.35 {
        c = mix(c, [0.16, 0.13, 0.20], 0.75);
    }
    rgb(c)
}

/// A spiral galaxy with a bright core and scattered stars.
fn galaxy(u: f32, v: f32, p: &([f32; 3], [f32; 3], [f32; 3]), seed: u64, detail: bool) -> (u8, u8, u8) {
    let dx = u - 0.5;
    let dy = (v - 0.5) * 1.7;
    let r = (dx * dx + dy * dy).sqrt();
    let a = dy.atan2(dx);
    let arm = (a * 2.0 - r * 13.0 + (seed % 47) as f32 * 0.13).sin() * 0.5 + 0.5;
    let dust = arm.powf(3.0) * (-r * 3.4).exp();
    let mut c = mix([0.012, 0.012, 0.045], p.1, dust * 0.95);
    let core = (-r * 15.0).exp();
    c = [c[0] + core * 0.95, c[1] + core * 0.85, c[2] + core * 0.72];
    let st = stars(u, v, seed, if detail { 0.014 } else { 0.007 });
    rgb([c[0] + st * 0.9, c[1] + st * 0.9, c[2] + st])
}

/// A signature accent drawn over the finished picture, chosen per id so
/// each wallpaper has one clear point of interest.
fn highlight(kind: u64, u: f32, v: f32, seed: u64, p: &([f32; 3], [f32; 3], [f32; 3])) -> [f32; 3] {
    let cx = 0.26 + ((seed >> 29) % 48) as f32 / 100.0;
    let cy = 0.24 + ((seed >> 33) % 44) as f32 / 100.0;
    let col = p.2;
    let glow = |g: f32| [col[0] * g, col[1] * g, col[2] * g];
    match kind {
        0 => {
            let d = ((u - cx).powi(2) + ((v - cy) * 1.7).powi(2)).sqrt();
            let r = 0.17 + ((seed >> 37) % 12) as f32 / 100.0;
            glow((-((d - r) / 0.014).powi(2)).exp() * 0.60)
        }
        1 => {
            let t = u * 0.75 + v * 0.55 - cx;
            glow((-(t / 0.055).powi(2)).exp() * 0.34)
        }
        2 => {
            let d = ((u - cx).powi(2) + ((v - cy) * 1.6).powi(2)).sqrt();
            let g = (-d * 5.0).exp() * 0.42;
            [g * 0.90, g * 0.95, g]
        }
        3 => {
            let g = stars(u, v, seed ^ 0xBEEF, 0.020) * 0.95;
            [g * 0.92, g * 0.96, g]
        }
        4 => {
            let edge = u.min(1.0 - u).min(v.min(1.0 - v));
            glow(if (0.012..0.022).contains(&edge) { 0.38 } else { 0.0 })
        }
        _ => {
            let (gx, gy) = ((u * 8.0).fract(), (v * 5.0).fract());
            let g = if gx < 0.012 || gy < 0.012 { 0.11 } else { 0.0 };
            [p.1[0] * g, p.1[1] * g, p.1[2] * g]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_style_renders_a_distinct_valid_bmp() {
        for style in STYLES {
            let a = render(&format!("gen-{style}-1"), (64, 36));
            let b = render(&format!("gen-{style}-2"), (64, 36));
            assert_eq!(&a[0..2], b"BM", "{style}");
            assert_eq!(u32::from_le_bytes(a[2..6].try_into().unwrap()) as usize, a.len());
            assert_eq!(i32::from_le_bytes(a[18..22].try_into().unwrap()), 64);
            assert_eq!(i32::from_le_bytes(a[22..26].try_into().unwrap()), -36);
            assert_ne!(a, b, "{style}: different seeds must give different pictures");
        }
    }

    #[test]
    fn ids_are_unique_across_the_whole_creative_catalog() {
        use std::collections::HashSet;
        let mut ids = HashSet::new();
        for style in STYLES {
            for n in 0..COUNT {
                assert!(ids.insert(format!("gen-{style}-{n}")));
            }
        }
        assert_eq!(ids.len(), STYLES.len() * COUNT);
        // A sample of id values must all render a well-formed 24-bit BMP.
        for style in STYLES {
            for n in [0, 7, COUNT / 2, COUNT - 1] {
                assert_eq!(render(&format!("gen-{style}-{n}"), (16, 16)).len(), 54 + 48 * 16);
            }
        }
    }
}
