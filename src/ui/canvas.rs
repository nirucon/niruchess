//! The low-resolution framebuffer everything is drawn into, the integer
//! scaler that puts it on the window (with the optional CRT look), and a
//! tiny PNG writer for screenshots.
//!
//! Colours are 0x00RRGGBB, the format softbuffer presents.

/// The logical resolution of the game.
pub const W: i32 = 480;
pub const H: i32 = 270;

#[derive(Clone)]
pub struct Canvas {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

impl Canvas {
    pub fn new(w: i32, h: i32) -> Self {
        Canvas {
            w,
            h,
            px: vec![0; (w * h) as usize],
        }
    }

    pub fn clear(&mut self, color: u32) {
        self.px.fill(color);
    }

    #[inline]
    pub fn set(&mut self, x: i32, y: i32, color: u32) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            self.px[(y * self.w + x) as usize] = color;
        }
    }

    #[inline]
    pub fn get(&self, x: i32, y: i32) -> u32 {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            self.px[(y * self.w + x) as usize]
        } else {
            0
        }
    }

    pub fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.w);
        let y1 = (y + h).min(self.h);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        for yy in y0..y1 {
            let row = (yy * self.w) as usize;
            self.px[row + x0 as usize..row + x1 as usize].fill(color);
        }
    }

    /// Mix `color` into a rectangle by `t` (0 keeps, 1 replaces).
    pub fn tint(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32, t: f32) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.w);
        let y1 = (y + h).min(self.h);
        for yy in y0..y1 {
            for xx in x0..x1 {
                let i = (yy * self.w + xx) as usize;
                self.px[i] = blend(self.px[i], color, t);
            }
        }
    }

    /// A one-pixel rectangle outline.
    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        self.fill(x, y, w, 1, color);
        self.fill(x, y + h - 1, w, 1, color);
        self.fill(x, y, 1, h, color);
        self.fill(x + w - 1, y, 1, h, color);
    }

    /// A rectangle outline `t` pixels thick.
    pub fn frame(&mut self, x: i32, y: i32, w: i32, h: i32, t: i32, color: u32) {
        for i in 0..t {
            self.rect(x + i, y + i, w - 2 * i, h - 2 * i, color);
        }
    }

    /// A 50 % checker dither of `color` over a rectangle.
    pub fn dither(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        for yy in y.max(0)..(y + h).min(self.h) {
            for xx in x.max(0)..(x + w).min(self.w) {
                if (xx + yy) & 1 == 0 {
                    self.px[(yy * self.w + xx) as usize] = color;
                }
            }
        }
    }

    /// A panel: filled box with a bevelled two-tone border, C64 style.
    #[allow(clippy::too_many_arguments)]
    pub fn panel(&mut self, x: i32, y: i32, w: i32, h: i32, fill: u32, light: u32, dark: u32) {
        self.fill(x, y, w, h, fill);
        self.fill(x, y, w, 1, light);
        self.fill(x, y, 1, h, light);
        self.fill(x, y + h - 1, w, 1, dark);
        self.fill(x + w - 1, y, 1, h, dark);
    }
}

pub fn rgb(r: u8, g: u8, b: u8) -> u32 {
    ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}

pub fn blend(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u32, y: u32| -> u32 {
        let x = (x & 0xff) as f32;
        let y = (y & 0xff) as f32;
        (x + (y - x) * t).round().clamp(0.0, 255.0) as u32
    };
    (mix(a >> 16, b >> 16) << 16) | (mix(a >> 8, b >> 8) << 8) | mix(a, b)
}

/// Relative luminance (WCAG).
pub fn luminance(c: u32) -> f32 {
    let ch = |v: u32| {
        let s = (v & 0xff) as f32 / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * ch(c >> 16) + 0.7152 * ch(c >> 8) + 0.0722 * ch(c)
}

/// WCAG contrast ratio, 1 to 21.
pub fn contrast(a: u32, b: u32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// How the logical frame sits in a window of `ww` x `wh` physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fit {
    pub scale: i32,
    pub ox: i32,
    pub oy: i32,
}

pub fn fit(ww: u32, wh: u32) -> Fit {
    let scale = ((ww as i32) / W).min((wh as i32) / H).max(1);
    Fit {
        scale,
        ox: (ww as i32 - W * scale) / 2,
        oy: (wh as i32 - H * scale) / 2,
    }
}

impl Fit {
    /// A window position in logical pixels (may lie outside the frame).
    pub fn to_logical(&self, x: f64, y: f64) -> (i32, i32) {
        (
            ((x as i32 - self.ox).div_euclid(self.scale)),
            ((y as i32 - self.oy).div_euclid(self.scale)),
        )
    }
}

/// Precomputed CRT shading for one window size: brightness per output row
/// position inside a scaled pixel, and a soft vignette.
pub struct Crt {
    key: (u32, u32, i32),
    row_gain: Vec<u16>,
    vignette: Vec<u16>,
}

impl Crt {
    pub fn new() -> Self {
        Crt {
            key: (0, 0, 0),
            row_gain: Vec::new(),
            vignette: Vec::new(),
        }
    }

    fn prepare(&mut self, ww: u32, wh: u32, f: Fit) {
        if self.key == (ww, wh, f.scale) {
            return;
        }
        self.key = (ww, wh, f.scale);
        let s = f.scale;
        // Scanlines: the last row of each scaled pixel row is darker; at
        // scale 2 only a little, so text stays crisp.
        self.row_gain = (0..s)
            .map(|r| {
                if s >= 3 && r == s - 1 {
                    170
                } else if s == 2 && r == 1 {
                    215
                } else {
                    256
                }
            })
            .collect();
        let fw = (W * s) as f32;
        let fh = (H * s) as f32;
        // Vignette per column and per row, multiplied at present time.
        let mut v = Vec::with_capacity((W * s + H * s) as usize);
        for x in 0..W * s {
            let d = (x as f32 + 0.5) / fw * 2.0 - 1.0;
            v.push((256.0 * (1.0 - 0.10 * d.powi(4))) as u16);
        }
        for y in 0..H * s {
            let d = (y as f32 + 0.5) / fh * 2.0 - 1.0;
            v.push((256.0 * (1.0 - 0.14 * d.powi(4))) as u16);
        }
        self.vignette = v;
    }
}

impl Default for Crt {
    fn default() -> Self {
        Self::new()
    }
}

#[inline]
fn scale_rgb(c: u32, g: u32) -> u32 {
    let r = (((c >> 16) & 0xff) * g) >> 8;
    let gg = (((c >> 8) & 0xff) * g) >> 8;
    let b = ((c & 0xff) * g) >> 8;
    (r.min(255) << 16) | (gg.min(255) << 8) | b.min(255)
}

#[inline]
fn add_glow(c: u32, n: u32) -> u32 {
    // c + 1/8 of the brighter neighbour, per channel, saturating.
    let ch = |s: u32| {
        let a = (c >> s) & 0xff;
        let b = (n >> s) & 0xff;
        let v = a + (b.saturating_sub(a) >> 2);
        v.min(255) << s
    };
    ch(16) | ch(8) | ch(0)
}

/// Draw `src` into the window buffer `out` (`ww` x `wh`), integer scaled,
/// centred on `border`. With `crt`, add scanlines, a soft horizontal glow
/// and a vignette.
pub fn present(
    src: &Canvas,
    out: &mut [u32],
    ww: u32,
    wh: u32,
    border: u32,
    crt: Option<&mut Crt>,
) {
    let f = fit(ww, wh);
    let s = f.scale;
    let (ww_i, wh_i) = (ww as i32, wh as i32);
    if out.len() < (ww * wh) as usize {
        return;
    }
    // Border bands.
    for y in 0..wh_i {
        let row = &mut out[(y * ww_i) as usize..((y + 1) * ww_i) as usize];
        if y < f.oy || y >= f.oy + H * s {
            row.fill(border);
        } else {
            let l = f.ox.clamp(0, ww_i) as usize;
            let r = (f.ox + W * s).clamp(0, ww_i) as usize;
            row[..l].fill(border);
            row[r..].fill(border);
        }
    }
    let mut line: Vec<u32> = vec![0; (W * s) as usize];
    match crt {
        None => {
            for ly in 0..H {
                let srow = &src.px[(ly * W) as usize..((ly + 1) * W) as usize];
                for (lx, c) in srow.iter().enumerate() {
                    let o = lx * s as usize;
                    line[o..o + s as usize].fill(*c);
                }
                for r in 0..s {
                    let y = f.oy + ly * s + r;
                    if y < 0 || y >= wh_i {
                        continue;
                    }
                    copy_line(out, &line, y, ww_i, f.ox);
                }
            }
        }
        Some(crt) => {
            crt.prepare(ww, wh, f);
            let vx = &crt.vignette[..(W * s) as usize];
            let vy = &crt.vignette[(W * s) as usize..];
            let mut glow: Vec<u32> = vec![0; W as usize];
            let mut shaded: Vec<u32> = vec![0; (W * s) as usize];
            for ly in 0..H {
                let srow = &src.px[(ly * W) as usize..((ly + 1) * W) as usize];
                for lx in 0..W as usize {
                    let l = if lx > 0 { srow[lx - 1] } else { srow[lx] };
                    let r = if lx + 1 < W as usize {
                        srow[lx + 1]
                    } else {
                        srow[lx]
                    };
                    let n = brighter(l, r);
                    glow[lx] = add_glow(srow[lx], n);
                }
                for (lx, c) in glow.iter().enumerate() {
                    let o = lx * s as usize;
                    line[o..o + s as usize].fill(*c);
                }
                for r in 0..s {
                    let y = f.oy + ly * s + r;
                    if y < 0 || y >= wh_i {
                        continue;
                    }
                    let rg =
                        (crt.row_gain[r as usize] as u32 * vy[(ly * s + r) as usize] as u32) >> 8;
                    for (i, c) in line.iter().enumerate() {
                        shaded[i] = scale_rgb(*c, (rg * vx[i] as u32) >> 8);
                    }
                    copy_line(out, &shaded, y, ww_i, f.ox);
                }
            }
        }
    }
}

#[inline]
fn brighter(a: u32, b: u32) -> u32 {
    let la = ((a >> 16) & 0xff) + ((a >> 8) & 0xff) + (a & 0xff);
    let lb = ((b >> 16) & 0xff) + ((b >> 8) & 0xff) + (b & 0xff);
    if la >= lb {
        a
    } else {
        b
    }
}

fn copy_line(out: &mut [u32], line: &[u32], y: i32, ww: i32, ox: i32) {
    let row = (y * ww) as usize;
    let (src_start, dst_start) = if ox < 0 {
        ((-ox) as usize, 0)
    } else {
        (0, ox as usize)
    };
    let n = (line.len().saturating_sub(src_start)).min((ww as usize).saturating_sub(dst_start));
    out[row + dst_start..row + dst_start + n].copy_from_slice(&line[src_start..src_start + n]);
}

/// Encode 0x00RRGGBB pixels as a PNG (stored deflate blocks; screenshots
/// only, so size does not matter).
pub fn png(w: u32, h: u32, px: &[u32]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((w * h * 3 + h) as usize);
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            let c = px[(y * w + x) as usize];
            raw.extend_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8]);
        }
    }
    let mut z = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65535).peekable();
    while let Some(ch) = chunks.next() {
        z.push(if chunks.peek().is_none() { 1 } else { 0 });
        let len = ch.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(ch);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut c = Vec::with_capacity(4 + data.len());
    c.extend_from_slice(kind);
    c.extend_from_slice(data);
    out.extend_from_slice(&crc32(&c).to_be_bytes());
}

fn adler32(d: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for x in d {
        a = (a + *x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn crc32(d: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for x in d {
        c ^= *x as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_is_integer_and_centred() {
        let f = fit(1920, 1080);
        assert_eq!(
            f,
            Fit {
                scale: 4,
                ox: 0,
                oy: 0
            }
        );
        let f = fit(2560, 1440);
        assert_eq!(f.scale, 5);
        assert_eq!(f.ox, (2560 - 2400) / 2);
        assert_eq!(fit(100, 100).scale, 1);
        assert_eq!(f.to_logical(f.ox as f64 + 7.0, f.oy as f64 + 12.0), (1, 2));
    }

    #[test]
    fn present_fills_the_window_in_both_modes() {
        let mut c = Canvas::new(W, H);
        c.clear(0x123456);
        for (ww, wh) in [(960u32, 540u32), (1000, 700), (300, 200)] {
            let mut out = vec![0u32; (ww * wh) as usize];
            present(&c, &mut out, ww, wh, 0x010203, None);
            assert!(out.contains(&0x123456));
            let mut crt = Crt::new();
            present(&c, &mut out, ww, wh, 0x010203, Some(&mut crt));
        }
    }

    #[test]
    fn png_header_and_crc() {
        let p = png(2, 1, &[0xff0000, 0x00ff00]);
        assert_eq!(&p[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
        assert_eq!(crc32(b"IEND"), 0xae42_6082);
    }

    #[test]
    fn contrast_bounds() {
        assert!((contrast(0xffffff, 0x000000) - 21.0).abs() < 0.01);
        assert!((contrast(0x777777, 0x777777) - 1.0).abs() < 0.001);
    }
}
