//! A tiny software painter for the starting window: anti-aliased polygons, gradients, images and
//! text masks into an opaque 32-bit pixel buffer. Both platforms show the same pixels, so the
//! window looks the same on Windows and Linux and a recording of the pixels is what a player sees.

/// A colour with straight (not premultiplied) alpha, channels 0..=1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rgba {
    pub(crate) r: f32,
    pub(crate) g: f32,
    pub(crate) b: f32,
    pub(crate) a: f32,
}

impl Rgba {
    pub(crate) const fn hex(rgb: u32) -> Self {
        Self {
            r: ((rgb >> 16) & 0xff) as f32 / 255.0,
            g: ((rgb >> 8) & 0xff) as f32 / 255.0,
            b: (rgb & 0xff) as f32 / 255.0,
            a: 1.0,
        }
    }

    pub(crate) fn alpha(self, a: f32) -> Self {
        Self { a: self.a * a.clamp(0.0, 1.0), ..self }
    }

    pub(crate) fn mix(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self {
            r: self.r + (other.r - self.r) * t,
            g: self.g + (other.g - self.g) * t,
            b: self.b + (other.b - self.b) * t,
            a: self.a + (other.a - self.a) * t,
        }
    }

    pub(crate) fn scale(self, k: f32) -> Self {
        Self { r: (self.r * k).min(1.0), g: (self.g * k).min(1.0), b: (self.b * k).min(1.0), a: self.a }
    }
}

/// A point in the scene's logical units (the window's size at 100% scaling).
pub(crate) type Point = (f32, f32);

/// Coverage of one glyph run or picture, one byte per pixel, at device scale.
pub(crate) struct Mask {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) coverage: Vec<u8>,
}

/// A picture with premultiplied alpha, channels 0..=1.
pub(crate) struct Image {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) pixels: Vec<[f32; 4]>,
    /// The pixels with a clear one-pixel border all round, made the first time it is drawn.
    padded: std::cell::OnceCell<Vec<[f32; 4]>>,
    /// The pixels as premultiplied 0xAARRGGBB words, made the first time it is copied unscaled.
    packed: std::cell::OnceCell<Vec<u32>>,
    /// Pixel art: scaled up with sharp block edges rather than smoothly.
    sharp: bool,
}

impl Image {
    pub(crate) fn new(width: usize, height: usize, pixels: Vec<[f32; 4]>) -> Self {
        Self {
            width,
            height,
            pixels,
            padded: std::cell::OnceCell::new(),
            packed: std::cell::OnceCell::new(),
            sharp: false,
        }
    }

    /// The same picture, drawn with sharp block edges (pixel art).
    pub(crate) fn crisp(self) -> Self {
        Self { sharp: true, ..self }
    }

    fn packed(&self) -> &[u32] {
        self.packed.get_or_init(|| {
            let byte = |v: f32| (v * 255.0 + 0.5).clamp(0.0, 255.0) as u32;
            self.pixels
                .iter()
                .map(|p| byte(p[3]) << 24 | byte(p[0]) << 16 | byte(p[1]) << 8 | byte(p[2]))
                .collect()
        })
    }

    fn padded(&self) -> &[[f32; 4]] {
        self.padded.get_or_init(|| {
            let stride = self.width + 2;
            let mut padded = vec![[0.0; 4]; stride * (self.height + 2)];
            for (y, row) in self.pixels.chunks_exact(self.width.max(1)).enumerate() {
                padded[(y + 1) * stride + 1..(y + 1) * stride + 1 + self.width].copy_from_slice(row);
            }
            padded
        })
    }

    /// Resized by area averaging, for good downscaling done once.
    pub(crate) fn resized(&self, width: usize, height: usize) -> Image {
        let (width, height) = (width.max(1), height.max(1));
        let (sx, sy) = (self.width as f32 / width as f32, self.height as f32 / height as f32);
        let mut pixels = vec![[0.0; 4]; width * height];
        for y in 0..height {
            let (top, bottom) = (y as f32 * sy, (y + 1) as f32 * sy);
            for x in 0..width {
                let (left, right) = (x as f32 * sx, (x + 1) as f32 * sx);
                let mut sum = [0.0f32; 4];
                let mut weight = 0.0;
                let mut row = top.floor() as usize;
                while (row as f32) < bottom && row < self.height {
                    let wy = (bottom.min(row as f32 + 1.0) - top.max(row as f32)).max(0.0);
                    let mut column = left.floor() as usize;
                    while (column as f32) < right && column < self.width {
                        let wx = (right.min(column as f32 + 1.0) - left.max(column as f32)).max(0.0);
                        let w = wx * wy;
                        let p = self.pixels[row * self.width + column];
                        for c in 0..4 {
                            sum[c] += p[c] * w;
                        }
                        weight += w;
                        column += 1;
                    }
                    row += 1;
                }
                if weight > 0.0 {
                    pixels[y * width + x] = sum.map(|v| v / weight);
                }
            }
        }
        Image::new(width, height, pixels)
    }
}

/// The pixel buffer: opaque 0x00RRGGBB, rows top to bottom, plus a coverage scratch buffer.
pub(crate) struct Canvas {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) scale: f32,
    pub(crate) pixels: Vec<u32>,
    cover: Vec<f32>,
}

#[inline]
fn blend(pixel: &mut u32, colour: Rgba, alpha: f32) {
    if alpha <= 0.0 {
        return;
    }
    let a = alpha.min(1.0);
    let p = *pixel;
    let channel = |shift: u32, value: f32| -> u32 {
        let d = ((p >> shift) & 0xff) as f32;
        let v = d + (value * 255.0 - d) * a;
        (v + 0.5).clamp(0.0, 255.0) as u32
    };
    *pixel = (channel(16, colour.r) << 16) | (channel(8, colour.g) << 8) | channel(0, colour.b);
}

impl Canvas {
    pub(crate) fn new(width: usize, height: usize, scale: f32) -> Self {
        Self { width, height, scale, pixels: vec![0; width * height], cover: Vec::new() }
    }

    /// Fills the whole canvas with a colour that may vary with position (logical units).
    pub(crate) fn fill_all(&mut self, paint: impl Fn(f32, f32) -> Rgba) {
        let s = self.scale;
        for y in 0..self.height {
            for x in 0..self.width {
                let c = paint((x as f32 + 0.5) / s, (y as f32 + 0.5) / s);
                blend(&mut self.pixels[y * self.width + x], c, c.a);
            }
        }
    }

    /// Fills a rectangle (logical units) with a colour that may vary with position.
    pub(crate) fn fill_rect(
        &mut self,
        left: f32,
        top: f32,
        right: f32,
        bottom: f32,
        paint: impl Fn(f32, f32) -> Rgba,
    ) {
        let s = self.scale;
        let x0 = ((left * s).floor().max(0.0) as usize).min(self.width);
        let x1 = ((right * s).ceil().max(0.0) as usize).min(self.width);
        let y0 = ((top * s).floor().max(0.0) as usize).min(self.height);
        let y1 = ((bottom * s).ceil().max(0.0) as usize).min(self.height);
        for y in y0..y1 {
            for x in x0..x1 {
                let c = paint((x as f32 + 0.5) / s, (y as f32 + 0.5) / s);
                blend(&mut self.pixels[y * self.width + x], c, c.a);
            }
        }
    }

    /// Fills a polygon (logical units, either winding) with anti-aliased edges.
    pub(crate) fn fill(&mut self, points: &[Point], paint: impl Fn(f32, f32) -> Rgba) {
        if points.len() < 3 {
            return;
        }
        let s = self.scale;
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for &(x, y) in points {
            min_x = min_x.min(x * s);
            min_y = min_y.min(y * s);
            max_x = max_x.max(x * s);
            max_y = max_y.max(y * s);
        }
        if !(min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite()) {
            return;
        }
        let (x0, y0) = (min_x.floor() as i64, min_y.floor() as i64);
        let (x1, y1) = (max_x.ceil() as i64, max_y.ceil() as i64);
        if x1 <= 0 || y1 <= 0 || x0 >= self.width as i64 || y0 >= self.height as i64 {
            return;
        }
        let bw = (x1 - x0) as usize + 2;
        let bh = (y1 - y0) as usize;
        if bw * bh > 16 * 1024 * 1024 {
            return;
        }
        let mut cover = std::mem::take(&mut self.cover);
        cover.clear();
        cover.resize(bw * bh, 0.0);
        let local = |&(x, y): &Point| (x * s - x0 as f32, y * s - y0 as f32);
        for i in 0..points.len() {
            let a = local(&points[i]);
            let b = local(&points[(i + 1) % points.len()]);
            accumulate_line(&mut cover, bw, bh, a, b);
        }
        for row in 0..bh {
            let y = y0 + row as i64;
            let mut sum = 0.0f32;
            let line = &cover[row * bw..(row + 1) * bw];
            if y < 0 || y >= self.height as i64 {
                continue;
            }
            for (column, delta) in line.iter().enumerate() {
                sum += delta;
                let coverage = sum.abs().min(1.0);
                if coverage < 1.0 / 512.0 {
                    continue;
                }
                let x = x0 + column as i64;
                if x < 0 || x >= self.width as i64 {
                    continue;
                }
                let c = paint((x as f32 + 0.5) / s, (y as f32 + 0.5) / s);
                blend(&mut self.pixels[y as usize * self.width + x as usize], c, c.a * coverage);
            }
        }
        self.cover = cover;
    }

    pub(crate) fn fill_solid(&mut self, points: &[Point], colour: Rgba) {
        self.fill(points, |_, _| colour);
    }

    /// Draws a premultiplied picture into a logical rectangle with bilinear sampling.
    pub(crate) fn draw_image(
        &mut self,
        image: &Image,
        left: f32,
        top: f32,
        width: f32,
        height: f32,
        alpha: f32,
    ) {
        let s = self.scale;
        let (dl, dt, dw, dh) = (left * s, top * s, width * s, height * s);
        if dw <= 0.0 || dh <= 0.0 || image.width == 0 || image.height == 0 {
            return;
        }
        let x0 = (dl.floor().max(0.0) as usize).min(self.width);
        let x1 = ((dl + dw).ceil().max(0.0) as usize).min(self.width);
        let y0 = (dt.floor().max(0.0) as usize).min(self.height);
        let y1 = ((dt + dh).ceil().max(0.0) as usize).min(self.height);
        // Drawn at its own size and fully opaque: copy it to the nearest pixel, with no resampling.
        if alpha >= 1.0 && (dw - image.width as f32).abs() < 0.6 && (dh - image.height as f32).abs() < 0.6 {
            self.copy_image(image, dl.round() as i64, dt.round() as i64);
            return;
        }
        let (kx, ky) = (image.width as f32 / dw, image.height as f32 / dh);
        let (sharp_x, sharp_y) = if image.sharp { (1.0 / kx, 1.0 / ky) } else { (1.0, 1.0) };
        // Source columns and weights, worked out once. Indexes are into the picture with a clear
        // one-pixel border all round (`Image::padded`), so no sample needs a bounds check.
        let stride = image.width + 2;
        let columns: Vec<(usize, f32)> = (x0..x1)
            .map(|x| {
                let u = ((x as f32 + 0.5 - dl) * kx - 0.5).clamp(-1.0, image.width as f32);
                let ux = u.floor();
                ((ux + 1.0) as usize, sharpen(u - ux, sharp_x))
            })
            .collect();
        let padded = image.padded();
        for y in y0..y1 {
            let v = ((y as f32 + 0.5 - dt) * ky - 0.5).clamp(-1.0, image.height as f32);
            let vy = v.floor();
            let fy = sharpen(v - vy, sharp_y);
            let upper = &padded[(vy + 1.0) as usize * stride..];
            let lower = &padded[((vy + 2.0) as usize).min(image.height + 1) * stride..];
            let row = &mut self.pixels[y * self.width + x0..y * self.width + x1];
            for (pixel, &(ux, fx)) in row.iter_mut().zip(&columns) {
                let next = (ux + 1).min(stride - 1);
                let (a, b, c, d) = (upper[ux], upper[next], lower[ux], lower[next]);
                if a[3] + b[3] + c[3] + d[3] <= 0.0 {
                    continue;
                }
                let mut p = [0.0f32; 4];
                for i in 0..4 {
                    let top = a[i] + (b[i] - a[i]) * fx;
                    let bottom = c[i] + (d[i] - c[i]) * fx;
                    p[i] = (top + (bottom - top) * fy) * alpha;
                }
                if p[3] > 0.002 {
                    over(pixel, p);
                }
            }
        }
    }

    /// Copies a premultiplied picture unscaled, its top left corner at device pixel (`left`, `top`).
    fn copy_image(&mut self, image: &Image, left: i64, top: i64) {
        let packed = image.packed();
        let x0 = left.max(0);
        let x1 = (left + image.width as i64).min(self.width as i64);
        if x0 >= x1 {
            return;
        }
        for y in top.max(0)..(top + image.height as i64).min(self.height as i64) {
            let source =
                &packed[(y - top) as usize * image.width + (x0 - left) as usize..][..(x1 - x0) as usize];
            let start = y as usize * self.width + x0 as usize;
            let row = &mut self.pixels[start..start + (x1 - x0) as usize];
            for (pixel, &p) in row.iter_mut().zip(source) {
                let a = p >> 24;
                if a == 0 {
                    continue;
                }
                if a == 255 {
                    *pixel = p & 0x00ff_ffff;
                    continue;
                }
                let keep = 255 - a;
                let q = *pixel;
                let channel = |shift: u32| (((q >> shift) & 0xff) * keep + 127) / 255 + ((p >> shift) & 0xff);
                *pixel = channel(16).min(255) << 16 | channel(8).min(255) << 8 | channel(0).min(255);
            }
        }
    }

    /// Draws a coverage mask in one colour. `left` and `top` are device pixels; `top` may be
    /// fractional, so text can rise smoothly.
    pub(crate) fn draw_mask(&mut self, mask: &Mask, left: i64, top: f32, colour: Rgba) {
        if mask.width == 0 || mask.height == 0 || colour.a <= 0.0 {
            return;
        }
        let (row0, fy) = (top.floor() as i64, top - top.floor());
        // Coverage weights for this row and the one above, in 1/65536ths of full colour.
        let weight = (colour.a.min(1.0) * 65536.0 / 255.0) as u32;
        let (now, above) = (((1.0 - fy) * 256.0) as u32, (fy * 256.0) as u32);
        let byte = |v: f32| (v * 255.0 + 0.5).clamp(0.0, 255.0) as u32;
        let (r, g, b) = (byte(colour.r), byte(colour.g), byte(colour.b));
        let x0 = left.max(0);
        let x1 = (left + mask.width as i64).min(self.width as i64);
        if x0 >= x1 {
            return;
        }
        let row_of = |row: i64| -> Option<&[u8]> {
            (0..mask.height as i64)
                .contains(&row)
                .then(|| &mask.coverage[row as usize * mask.width..(row as usize + 1) * mask.width])
        };
        for y in 0..=mask.height as i64 {
            let cy = row0 + y;
            if cy < 0 || cy >= self.height as i64 {
                continue;
            }
            let (here, up) = (row_of(y), row_of(y - 1));
            let start = cy as usize * self.width;
            for cx in x0..x1 {
                let x = (cx - left) as usize;
                let c = here.map_or(0, |r| u32::from(r[x])) * now + up.map_or(0, |r| u32::from(r[x])) * above;
                if c == 0 {
                    continue;
                }
                // c is coverage times 256 (0..=65280); a is alpha in 0..=256.
                let a = ((c * weight) >> 16).min(256);
                let pixel = &mut self.pixels[start + cx as usize];
                let q = *pixel;
                let mix = |shift: u32, value: u32| {
                    let d = (q >> shift) & 0xff;
                    (d * (256 - a) + value * a) >> 8
                };
                *pixel = mix(16, r) << 16 | mix(8, g) << 8 | mix(0, b);
            }
        }
    }
}

/// A bilinear weight made steeper by `k` (device pixels per source pixel), so a scaled-up pixel
/// keeps a hard edge one device pixel wide. `k` of 1 or less leaves it as it is.
fn sharpen(f: f32, k: f32) -> f32 {
    if k <= 1.0 {
        f
    } else {
        ((f - 0.5) * k + 0.5).clamp(0.0, 1.0)
    }
}

/// Puts a premultiplied colour over an opaque pixel.
#[inline]
fn over(pixel: &mut u32, p: [f32; 4]) {
    let q = *pixel;
    let keep = 1.0 - p[3];
    let channel = |shift: u32, value: f32| -> u32 {
        let d = ((q >> shift) & 0xff) as f32;
        (value * 255.0 + d * keep + 0.5).clamp(0.0, 255.0) as u32
    };
    *pixel = (channel(16, p[0]) << 16) | (channel(8, p[1]) << 8) | channel(0, p[2]);
}

impl Canvas {
    /// Draws a picture `width` by `height` (logical units) turned by `angle` radians about
    /// `pivot`, which is the point at `anchor` (fractions of the picture's width and height).
    pub(crate) fn draw_image_turned(
        &mut self,
        image: &Image,
        pivot: Point,
        anchor: (f32, f32),
        width: f32,
        height: f32,
        angle: f32,
    ) {
        let s = self.scale;
        let (w, h) = (width * s, height * s);
        if w <= 0.0 || h <= 0.0 || image.width == 0 || image.height == 0 {
            return;
        }
        let (px, py) = (pivot.0 * s, pivot.1 * s);
        let (sin, cos) = angle.sin_cos();
        // The picture's corners relative to the pivot, turned, for the area to cover.
        let corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(a, b): (f32, f32)| {
            let (x, y) = ((a - anchor.0) * w, (b - anchor.1) * h);
            (px + x * cos - y * sin, py + x * sin + y * cos)
        });
        let left = corners.iter().map(|c| c.0).fold(f32::MAX, f32::min).floor().max(0.0) as usize;
        let right =
            (corners.iter().map(|c| c.0).fold(f32::MIN, f32::max).ceil().max(0.0) as usize).min(self.width);
        let top = corners.iter().map(|c| c.1).fold(f32::MAX, f32::min).floor().max(0.0) as usize;
        let bottom =
            (corners.iter().map(|c| c.1).fold(f32::MIN, f32::max).ceil().max(0.0) as usize).min(self.height);
        let (kx, ky) = (image.width as f32 / w, image.height as f32 / h);
        let (sharp_x, sharp_y) = if image.sharp { (1.0 / kx, 1.0 / ky) } else { (1.0, 1.0) };
        let stride = image.width + 2;
        let padded = image.padded();
        for y in top..bottom {
            for x in left..right {
                let (dx, dy) = (x as f32 + 0.5 - px, y as f32 + 0.5 - py);
                // Back into the unturned picture.
                let (ux, uy) = (dx * cos + dy * sin, -dx * sin + dy * cos);
                let u = (ux / w + anchor.0) * image.width as f32 - 0.5;
                let v = (uy / h + anchor.1) * image.height as f32 - 0.5;
                if u < -1.0 || v < -1.0 || u > image.width as f32 || v > image.height as f32 {
                    continue;
                }
                let (u0, v0) = (u.floor(), v.floor());
                let (fx, fy) = (sharpen(u - u0, sharp_x), sharpen(v - v0, sharp_y));
                let (col, row) = ((u0 + 1.0) as usize, (v0 + 1.0) as usize);
                let next_col = (col + 1).min(stride - 1);
                let next_row = (row + 1).min(image.height + 1);
                let (a, b) = (padded[row * stride + col], padded[row * stride + next_col]);
                let (c, d) = (padded[next_row * stride + col], padded[next_row * stride + next_col]);
                if a[3] + b[3] + c[3] + d[3] <= 0.0 {
                    continue;
                }
                let mut p = [0.0f32; 4];
                for i in 0..4 {
                    let upper = a[i] + (b[i] - a[i]) * fx;
                    let lower = c[i] + (d[i] - c[i]) * fx;
                    p[i] = upper + (lower - upper) * fy;
                }
                if p[3] > 0.002 {
                    over(&mut self.pixels[y * self.width + x], p);
                }
            }
        }
    }

    /// Draws a coverage mask through an affine map (logical units): mask pixel (x, y) lands at
    /// `origin + ax * x + ay * y`. Used for numbers on dice faces and for text that pops.
    pub(crate) fn draw_mask_affine(
        &mut self,
        mask: &Mask,
        origin: Point,
        ax: Point,
        ay: Point,
        colour: Rgba,
    ) {
        if mask.width == 0 || mask.height == 0 {
            return;
        }
        let s = self.scale;
        let (ox, oy) = (origin.0 * s, origin.1 * s);
        let (xx, xy, yx, yy) = (ax.0 * s, ax.1 * s, ay.0 * s, ay.1 * s);
        let det = xx * yy - xy * yx;
        if det.abs() < 1e-6 {
            return;
        }
        let (w, h) = (mask.width as f32, mask.height as f32);
        let corners = [
            (ox, oy),
            (ox + xx * w, oy + xy * w),
            (ox + yx * h, oy + yy * h),
            (ox + xx * w + yx * h, oy + xy * w + yy * h),
        ];
        let min_x = corners.iter().map(|c| c.0).fold(f32::MAX, f32::min).floor().max(0.0) as usize;
        let max_x =
            (corners.iter().map(|c| c.0).fold(f32::MIN, f32::max).ceil().max(0.0) as usize).min(self.width);
        let min_y = corners.iter().map(|c| c.1).fold(f32::MAX, f32::min).floor().max(0.0) as usize;
        let max_y =
            (corners.iter().map(|c| c.1).fold(f32::MIN, f32::max).ceil().max(0.0) as usize).min(self.height);
        let at = |x: i64, y: i64| -> f32 {
            if x < 0 || y < 0 || x >= mask.width as i64 || y >= mask.height as i64 {
                0.0
            } else {
                f32::from(mask.coverage[y as usize * mask.width + x as usize]) / 255.0
            }
        };
        for py in min_y..max_y {
            for px in min_x..max_x {
                let (dx, dy) = (px as f32 + 0.5 - ox, py as f32 + 0.5 - oy);
                let mx = (dx * yy - dy * yx) / det - 0.5;
                let my = (xx * dy - xy * dx) / det - 0.5;
                if mx < -1.0 || my < -1.0 || mx > w || my > h {
                    continue;
                }
                let (x0, y0) = (mx.floor() as i64, my.floor() as i64);
                let (fx, fy) = (mx - mx.floor(), my - my.floor());
                let top = at(x0, y0) * (1.0 - fx) + at(x0 + 1, y0) * fx;
                let bottom = at(x0, y0 + 1) * (1.0 - fx) + at(x0 + 1, y0 + 1) * fx;
                let coverage = top * (1.0 - fy) + bottom * fy;
                if coverage > 0.0 {
                    blend(&mut self.pixels[py * self.width + px], colour, colour.a * coverage);
                }
            }
        }
    }
}

/// Adds one edge's signed area to the coverage buffer (the accumulation method used by font
/// rasterisers): summing a row left to right then gives each pixel's exact coverage.
fn accumulate_line(cover: &mut [f32], width: usize, height: usize, p0: Point, p1: Point) {
    if (p0.1 - p1.1).abs() <= f32::EPSILON {
        return;
    }
    let (dir, p0, p1) = if p0.1 < p1.1 { (1.0, p0, p1) } else { (-1.0, p1, p0) };
    let dxdy = (p1.0 - p0.0) / (p1.1 - p0.1);
    let mut x = p0.0;
    let y_start = p0.1.max(0.0) as usize;
    if p0.1 < 0.0 {
        x -= p0.1 * dxdy;
    }
    let y_end = height.min(p1.1.ceil().max(0.0) as usize);
    let limit = width as i64 - 1;
    let mut add = |index: i64, row: usize, value: f32| {
        let index = index.clamp(0, limit) as usize;
        cover[row * width + index] += value;
    };
    for y in y_start..y_end {
        let dy = ((y + 1) as f32).min(p1.1) - (y as f32).max(p0.1);
        let x_next = x + dxdy * dy;
        let d = dy * dir;
        let (xa, xb) = if x < x_next { (x, x_next) } else { (x_next, x) };
        let xa_floor = xa.floor();
        let xa_i = xa_floor as i64;
        let xb_ceil = xb.ceil();
        let xb_i = xb_ceil as i64;
        if xb_i <= xa_i + 1 {
            let xm = 0.5 * (x + x_next) - xa_floor;
            add(xa_i, y, d - d * xm);
            add(xa_i + 1, y, d * xm);
        } else {
            let s = (xb - xa).recip();
            let xa_f = xa - xa_floor;
            let a0 = 0.5 * s * (1.0 - xa_f) * (1.0 - xa_f);
            let xb_f = xb - xb_ceil + 1.0;
            let am = 0.5 * s * xb_f * xb_f;
            add(xa_i, y, d * a0);
            if xb_i == xa_i + 2 {
                add(xa_i + 1, y, d * (1.0 - a0 - am));
            } else {
                let a1 = s * (1.5 - xa_f);
                add(xa_i + 1, y, d * (a1 - a0));
                for xi in xa_i + 2..xb_i - 1 {
                    add(xi, y, d * s);
                }
                let a2 = a1 + (xb_i - xa_i - 3) as f32 * s;
                add(xb_i - 1, y, d * (1.0 - a2 - am));
            }
            add(xb_i, y, d * am);
        }
        x = x_next;
    }
}

/// Points around an ellipse.
pub(crate) fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32, scale: f32) -> Vec<Point> {
    let n = ((rx.max(ry) * scale * 1.2) as usize).clamp(12, 96);
    (0..n)
        .map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            (cx + rx * a.cos(), cy + ry * a.sin())
        })
        .collect()
}

/// A four-pointed twinkle.
pub(crate) fn sparkle(cx: f32, cy: f32, r: f32) -> Vec<Point> {
    let w = r * 0.26;
    vec![
        (cx, cy - r),
        (cx + w, cy - w),
        (cx + r, cy),
        (cx + w, cy + w),
        (cx, cy + r),
        (cx - w, cy + w),
        (cx - r, cy),
        (cx - w, cy - w),
    ]
}

/// Decodes a PNG (any colour type, palette ones included) into a premultiplied image.
pub(crate) fn decode_png(bytes: &[u8]) -> Option<Image> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;
    let channels = match info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::GrayscaleAlpha => 2,
        _ => return None,
    };
    let (width, height) = (info.width as usize, info.height as usize);
    let mut pixels = Vec::with_capacity(width * height);
    for row in buffer.chunks(info.line_size).take(height) {
        for p in row.chunks_exact(channels).take(width) {
            let (r, g, b, a) =
                if channels == 4 { (p[0], p[1], p[2], p[3]) } else { (p[0], p[0], p[0], p[1]) };
            let a = f32::from(a) / 255.0;
            pixels.push([f32::from(r) / 255.0 * a, f32::from(g) / 255.0 * a, f32::from(b) / 255.0 * a, a]);
        }
    }
    Some(Image::new(width, height, pixels))
}
