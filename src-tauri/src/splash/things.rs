//! What each pass throws onto the map: a die of some kind, a pair of percentile dice, a mahjong
//! tile, a coin or a playing card. Each is a small solid seen from the map's angle, tumbles in,
//! and comes to rest showing a result the way the real thing does.

use super::paint::{ellipse, Canvas, Mask, Point, Rgba};
use super::scene::{Font, Typesetter};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

type Vec3 = [f32; 3];
type Mat = [[f32; 3]; 3];

const IDENTITY: Mat = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

fn mul(a: &Mat, b: &Mat) -> Mat {
    let mut m = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            m[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    m
}

fn apply(m: &Mat, v: Vec3) -> Vec3 {
    [0, 1, 2].map(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2])
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn times(a: Vec3, k: f32) -> Vec3 {
    a.map(|x| x * k)
}

fn normalise(v: Vec3) -> Vec3 {
    let l = dot(v, v).sqrt();
    if l < 1e-9 {
        v
    } else {
        times(v, 1.0 / l)
    }
}

fn rot_x(a: f32) -> Mat {
    let (s, c) = a.sin_cos();
    [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]]
}

fn rot_y(a: f32) -> Mat {
    let (s, c) = a.sin_cos();
    [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]]
}

fn rot_z(a: f32) -> Mat {
    let (s, c) = a.sin_cos();
    [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]]
}

/// Rotation by `angle` about a unit `axis`.
fn axis_angle(axis: Vec3, angle: f32) -> Mat {
    let [x, y, z] = normalise(axis);
    let (s, c) = angle.sin_cos();
    let t = 1.0 - c;
    [
        [t * x * x + c, t * x * y - s * z, t * x * z + s * y],
        [t * x * y + s * z, t * y * y + c, t * y * z - s * x],
        [t * x * z - s * y, t * y * z + s * x, t * z * z + c],
    ]
}

/// The rotation that turns `from` onto `to` (both unit).
fn align(from: Vec3, to: Vec3) -> Mat {
    let axis = cross(from, to);
    let d = dot(from, to).clamp(-1.0, 1.0);
    if dot(axis, axis) < 1e-10 {
        if d > 0.0 {
            return IDENTITY;
        }
        let other = if from[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] };
        return axis_angle(cross(from, other), PI);
    }
    axis_angle(axis, d.acos())
}

/// The convex hull, by the monotone chain.
pub(crate) fn hull(mut points: Vec<Point>) -> Vec<Point> {
    points.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let cross = |o: Point, a: Point, b: Point| (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0);
    let mut lower: Vec<Point> = Vec::new();
    for &p in &points {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<Point> = Vec::new();
    for &p in points.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// The map's viewing angle: 45 degrees round, 30 degrees down.
fn view() -> Mat {
    mul(&rot_x(PI / 6.0), &rot_y(PI / 4.0))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    D6,
    D8,
    D10Tens,
    D10Units,
    D12,
    D20,
    Mahjong,
    Coin,
    Card,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Suit {
    Spades,
    Hearts,
    Diamonds,
    Clubs,
}

#[derive(Clone, Debug)]
enum Label {
    Plain,
    Pips(u8),
    Number(String),
    Circles(u8),
    Heads,
    Tails,
    Card(&'static str, Suit),
    CardBack,
    /// A mahjong tile's side: ivory face layer over the green back.
    TileSide,
}

struct Face {
    vertices: Vec<usize>,
    normal: Vec3,
    centre: Vec3,
    up: Vec3,
    right: Vec3,
    extent: f32,
    /// How far the face reaches along `right` and `up`.
    half: (f32, f32),
    label: Label,
    colour: Rgba,
    value: u32,
}

struct Solid {
    vertices: Vec<Vec3>,
    faces: Vec<Face>,
    edge: Rgba,
    ink: Rgba,
    inset: f32,
    size: f32,
}

impl Solid {
    /// Builds faces from vertex sets; each face's corners are sorted round its outward normal.
    fn new(vertices: Vec<Vec3>, sets: Vec<Vec<usize>>, size: f32) -> Self {
        let faces = sets
            .into_iter()
            .map(|set| {
                let centre =
                    times(set.iter().fold([0.0; 3], |acc, &i| add(acc, vertices[i])), 1.0 / set.len() as f32);
                let a = sub(vertices[set[0]], centre);
                let b = sub(vertices[set[1]], centre);
                let mut normal = normalise(cross(a, b));
                if dot(normal, centre) < 0.0 {
                    normal = times(normal, -1.0);
                }
                // "Up" points at the corner farthest from the centre (a kite's tip); any corner
                // of a regular face.
                let far = set
                    .iter()
                    .copied()
                    .max_by(|&i, &j| {
                        let (di, dj) = (sub(vertices[i], centre), sub(vertices[j], centre));
                        dot(di, di).total_cmp(&(dot(dj, dj) + 1e-4))
                    })
                    .unwrap_or(set[0]);
                let up = normalise(sub(vertices[far], centre));
                let right = cross(up, normal);
                let mut sorted = set.clone();
                sorted.sort_by(|&i, &j| {
                    let (di, dj) = (sub(vertices[i], centre), sub(vertices[j], centre));
                    let ai = dot(di, up).atan2(dot(di, right));
                    let aj = dot(dj, up).atan2(dot(dj, right));
                    ai.total_cmp(&aj)
                });
                let extent = (0..sorted.len())
                    .map(|k| {
                        let p = vertices[sorted[k]];
                        let q = vertices[sorted[(k + 1) % sorted.len()]];
                        let edge = sub(q, p);
                        let to = sub(centre, p);
                        let along = dot(to, edge) / dot(edge, edge);
                        let foot = add(p, times(edge, along));
                        let d = sub(centre, foot);
                        dot(d, d).sqrt()
                    })
                    .fold(f32::MAX, f32::min);
                Face {
                    vertices: sorted,
                    normal,
                    centre,
                    up,
                    right,
                    extent,
                    half: (0.0, 0.0),
                    label: Label::Plain,
                    colour: Rgba::hex(0xffffff),
                    value: 0,
                }
            })
            .collect();
        let mut solid =
            Self { vertices, faces, edge: Rgba::hex(0x000000), ink: Rgba::hex(0x000000), inset: 0.9, size };
        solid.measure();
        solid
    }

    /// Works out each face's reach along its own axes.
    fn measure(&mut self) {
        for face in &mut self.faces {
            let reach = |axis: Vec3| {
                face.vertices
                    .iter()
                    .map(|&i| dot(sub(self.vertices[i], face.centre), axis).abs())
                    .fold(0.0, f32::max)
            };
            face.half = (reach(face.right), reach(face.up));
        }
    }

    /// Faces whose corners are the vertices farthest along each direction.
    fn from_directions(vertices: Vec<Vec3>, directions: &[Vec3], size: f32) -> Self {
        let sets = directions
            .iter()
            .map(|&d| {
                let best = vertices.iter().map(|&v| dot(v, d)).fold(f32::MIN, f32::max);
                (0..vertices.len()).filter(|&i| dot(vertices[i], d) > best - 1e-3).collect()
            })
            .collect();
        Self::new(vertices, sets, size)
    }

    /// The faces of a convex solid: every plane through three corners with no corner beyond it.
    fn hull(vertices: Vec<Vec3>, size: f32) -> Self {
        let n = vertices.len();
        let mut sets: Vec<Vec<usize>> = Vec::new();
        for a in 0..n {
            for b in a + 1..n {
                for c in b + 1..n {
                    let normal = cross(sub(vertices[b], vertices[a]), sub(vertices[c], vertices[a]));
                    if dot(normal, normal) < 1e-8 {
                        continue;
                    }
                    let normal = normalise(normal);
                    let d = dot(normal, vertices[a]);
                    let sides: Vec<f32> = vertices.iter().map(|&v| dot(normal, v) - d).collect();
                    let outward = sides.iter().all(|&x| x < 1e-4);
                    let inward = sides.iter().all(|&x| x > -1e-4);
                    if !(outward || inward) {
                        continue;
                    }
                    let set: Vec<usize> = (0..n).filter(|&i| sides[i].abs() < 1e-4).collect();
                    if !sets.contains(&set) {
                        sets.push(set);
                    }
                }
            }
        }
        Self::new(vertices, sets, size)
    }

    /// Numbers opposite faces so they add up to `count + 1`, as real dice do.
    fn number_opposites(&mut self, count: u32) {
        let mut next = 1;
        for i in 0..self.faces.len() {
            if self.faces[i].value != 0 {
                continue;
            }
            let n = self.faces[i].normal;
            let opposite = (0..self.faces.len())
                .filter(|&j| j != i && self.faces[j].value == 0)
                .min_by(|&a, &b| dot(self.faces[a].normal, n).total_cmp(&dot(self.faces[b].normal, n)));
            self.faces[i].value = next;
            if let Some(j) = opposite {
                self.faces[j].value = count + 1 - next;
            }
            next += 1;
        }
    }

    fn colour(mut self, body: Rgba, edge: Rgba, ink: Rgba) -> Self {
        for face in &mut self.faces {
            face.colour = body;
        }
        self.edge = edge;
        self.ink = ink;
        self
    }

    fn numbered(mut self) -> Self {
        for face in &mut self.faces {
            let mut text = face.value.to_string();
            if face.value == 6 || face.value == 9 {
                text.push('.');
            }
            face.label = Label::Number(text);
        }
        self
    }

    /// A box; `labels` gives the +y face and the -y face.
    fn cuboid(half: Vec3, size: f32, top: Label, bottom: Label) -> Self {
        let mut vertices = Vec::new();
        for x in [-1.0, 1.0] {
            for y in [-1.0, 1.0] {
                for z in [-1.0, 1.0] {
                    vertices.push([x * half[0], y * half[1], z * half[2]]);
                }
            }
        }
        let directions = [
            [0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0],
            [1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, 0.0, -1.0],
        ];
        let mut solid = Self::from_directions(vertices, &directions, size);
        for (k, face) in solid.faces.iter_mut().enumerate() {
            // Text and pictures run along the long side, top towards -z; sides stand upright.
            face.up = if k < 2 { [0.0, 0.0, -1.0] } else { [0.0, 1.0, 0.0] };
            face.right = cross(face.up, face.normal);
            face.label = match k {
                0 => top.clone(),
                1 => bottom.clone(),
                _ => Label::Plain,
            };
            face.value = u32::from(k == 0);
        }
        solid.measure();
        solid
    }

    fn rest_on(&self, value: u32) -> Mat {
        let face = self.faces.iter().find(|f| f.value == value).unwrap_or(&self.faces[0]);
        align(face.normal, [0.0, 1.0, 0.0])
    }

    /// The lowest point under rotation `r`, in units of `size`.
    fn lowest(&self, r: &Mat) -> f32 {
        self.vertices.iter().map(|&v| apply(r, v)[1]).fold(f32::MAX, f32::min)
    }

    fn draw(
        &self,
        c: &mut Canvas,
        r: &Mat,
        centre: Point,
        scale: f32,
        masks: &mut Masks,
        typesetter: &mut dyn Typesetter,
    ) {
        let m = mul(&view(), r);
        let size = self.size * scale;
        let project = |v: Vec3| {
            let p = apply(&m, v);
            (centre.0 + p[0] * size, centre.1 - p[1] * size)
        };
        let outline: Vec<Point> = self.vertices.iter().map(|&v| project(v)).collect();
        let outline = hull(outline)
            .into_iter()
            .map(|(x, y)| {
                let (dx, dy) = (x - centre.0, y - centre.1);
                let l = (dx * dx + dy * dy).sqrt().max(1e-3);
                (x + dx / l * 0.8, y + dy / l * 0.8)
            })
            .collect::<Vec<_>>();
        c.fill_solid(&outline, self.edge);
        let light = normalise([-0.45, 0.8, 0.55]);
        for face in &self.faces {
            let n = apply(&m, face.normal);
            if n[2] <= 0.01 {
                continue;
            }
            let shade = 0.6 + 0.42 * dot(n, light).max(0.0);
            let fc = project(face.centre);
            let polygon: Vec<Point> = face
                .vertices
                .iter()
                .map(|&i| {
                    let p = project(self.vertices[i]);
                    (fc.0 + (p.0 - fc.0) * self.inset, fc.1 + (p.1 - fc.1) * self.inset)
                })
                .collect();
            c.fill_solid(&polygon, face.colour.scale(shade));
            let at = |a: f32, b: f32| project(add(face.centre, add(times(face.right, a), times(face.up, b))));
            let ink = self.ink.scale(0.75 + 0.25 * shade);
            paint_label(c, face, &at, ink, shade, masks, typesetter);
        }
    }
}

/// Text masks made once and kept.
pub(crate) type Masks = HashMap<(String, Font), Mask>;

pub(crate) fn mask<'a>(
    masks: &'a mut Masks,
    typesetter: &mut dyn Typesetter,
    text: &str,
    font: Font,
) -> &'a Mask {
    masks.entry((text.to_owned(), font)).or_insert_with(|| typesetter.mask(text, font))
}

/// Draws text centred at face point (0, 0) of a face, `height` face units tall.
fn face_text(
    c: &mut Canvas,
    at: &dyn Fn(f32, f32) -> Point,
    text: &Mask,
    centre: (f32, f32),
    height: f32,
    turn: bool,
    ink: Rgba,
) {
    if text.height == 0 {
        return;
    }
    let k = height / text.height as f32 * if turn { -1.0 } else { 1.0 };
    let p0 = at(centre.0, centre.1);
    let a = at(centre.0 + 1.0, centre.1);
    let b = at(centre.0, centre.1 + 1.0);
    let (ax, ay) = ((a.0 - p0.0) * k, (a.1 - p0.1) * k);
    let (bx, by) = ((b.0 - p0.0) * k, (b.1 - p0.1) * k);
    let (w, h) = (text.width as f32, text.height as f32);
    let origin = (p0.0 - ax * w / 2.0 + bx * h / 2.0, p0.1 - ay * w / 2.0 + by * h / 2.0);
    c.draw_mask_affine(text, origin, (ax, ay), (-bx, -by), ink);
}

fn paint_label(
    c: &mut Canvas,
    face: &Face,
    at: &dyn Fn(f32, f32) -> Point,
    ink: Rgba,
    shade: f32,
    masks: &mut Masks,
    typesetter: &mut dyn Typesetter,
) {
    let circle = |cx: f32, cy: f32, r: f32| -> Vec<Point> {
        (0..16)
            .map(|k| {
                let a = k as f32 / 16.0 * TAU;
                at(cx + r * a.cos(), cy + r * a.sin())
            })
            .collect()
    };
    match &face.label {
        Label::Plain => {}
        Label::Pips(n) => {
            for &(x, y) in pips(*n) {
                c.fill_solid(&circle(x * face.extent, y * face.extent, 0.17 * face.extent), ink);
            }
        }
        Label::Number(text) => {
            let m = mask(masks, typesetter, text, Font::Number);
            face_text(c, at, m, (0.0, -0.08 * face.extent), face.extent * 1.05, false, ink);
        }
        Label::Circles(n) => {
            let colours = [Rgba::hex(0x2f6fd0), Rgba::hex(0x2e9a62), Rgba::hex(0xd04a3c)];
            let spots = circles(*n);
            let r = if *n == 1 {
                0.42
            } else if *n <= 4 {
                0.24
            } else {
                0.18
            };
            for (k, &(x, y)) in spots.iter().enumerate() {
                let colour = colours[(k + *n as usize) % 3].scale(0.7 + 0.3 * shade);
                c.fill_solid(&circle(x, y, r), colour);
                c.fill_solid(&circle(x, y, r * 0.66), face.colour.scale(shade));
                c.fill_solid(&circle(x, y, r * 0.36), colour);
            }
        }
        Label::Heads | Label::Tails => {
            c.fill_solid(&circle(0.0, 0.0, 0.84), ink);
            c.fill_solid(&circle(0.0, 0.0, 0.74), face.colour.scale(shade));
            if matches!(face.label, Label::Heads) {
                let star: Vec<Point> = (0..10)
                    .map(|k| {
                        let a = k as f32 / 10.0 * TAU + PI / 2.0;
                        let r = if k % 2 == 0 { 0.52 } else { 0.22 };
                        at(r * a.cos(), r * a.sin())
                    })
                    .collect();
                c.fill_solid(&star, ink);
            } else {
                c.fill_solid(&circle(0.0, 0.0, 0.48), ink);
                c.fill_solid(&circle(0.2, 0.14, 0.42), face.colour.scale(shade));
            }
        }
        Label::Card(rank, suit) => {
            let red = matches!(suit, Suit::Hearts | Suit::Diamonds);
            let colour =
                if red { Rgba::hex(0xd23c3c) } else { Rgba::hex(0x1c2128) }.scale(0.75 + 0.25 * shade);
            // An ace shows one big suit; other cards their rank, big, over a smaller suit.
            let (suit_size, suit_y) = if *rank == "A" { (0.42, 0.0) } else { (0.2, -0.42) };
            for part in suit_shape(*suit) {
                let points: Vec<Point> =
                    part.iter().map(|&(x, y)| at(x * suit_size, suit_y + y * suit_size)).collect();
                c.fill_solid(&points, colour);
            }
            if *rank != "A" {
                let big = mask(masks, typesetter, rank, Font::Result);
                face_text(c, at, big, (0.0, 0.18), 0.62, false, colour);
            }
            let m = mask(masks, typesetter, rank, Font::Number);
            face_text(c, at, m, (-0.5, 0.72), 0.36, false, colour);
            face_text(c, at, m, (0.5, -0.72), 0.36, true, colour);
        }
        Label::TileSide => {
            let (w, h) = face.half;
            let back = [at(-w, -h), at(w, -h), at(w, -0.1 * h), at(-w, -0.1 * h)];
            c.fill_solid(&back, Rgba::hex(0x2f8f6a).scale(shade));
        }
        Label::CardBack => {
            let inner = [at(-0.56, 0.86), at(0.56, 0.86), at(0.56, -0.86), at(-0.56, -0.86)];
            c.fill_solid(&inner, Rgba::hex(0xb39dff).scale(shade));
            let middle = [at(-0.5, 0.8), at(0.5, 0.8), at(0.5, -0.8), at(-0.5, -0.8)];
            c.fill_solid(&middle, face.colour.scale(shade));
            let diamond = [at(0.0, 0.42), at(0.28, 0.0), at(0.0, -0.42), at(-0.28, 0.0)];
            c.fill_solid(&diamond, Rgba::hex(0xb39dff).scale(shade));
        }
    }
}

fn pips(value: u8) -> &'static [(f32, f32)] {
    const O: f32 = 0.5;
    match value {
        1 => &[(0.0, 0.0)],
        2 => &[(-O, -O), (O, O)],
        3 => &[(-O, -O), (0.0, 0.0), (O, O)],
        4 => &[(-O, -O), (O, -O), (-O, O), (O, O)],
        5 => &[(-O, -O), (O, -O), (0.0, 0.0), (-O, O), (O, O)],
        _ => &[(-O, -O), (O, -O), (-O, 0.0), (O, 0.0), (-O, O), (O, O)],
    }
}

/// Where the circles sit on a "circles" mahjong tile, face units (tile face 0.72 by 1.0).
fn circles(n: u8) -> Vec<(f32, f32)> {
    let (x, y) = (0.3, 0.56);
    match n {
        1 => vec![(0.0, 0.0)],
        2 => vec![(0.0, 0.42), (0.0, -0.42)],
        3 => vec![(-0.36, 0.56), (0.0, 0.0), (0.36, -0.56)],
        4 => vec![(-x, 0.4), (x, 0.4), (-x, -0.4), (x, -0.4)],
        5 => vec![(-x, 0.5), (x, 0.5), (0.0, 0.0), (-x, -0.5), (x, -0.5)],
        6 => vec![(-x, y), (x, y), (-x, 0.0), (x, 0.0), (-x, -y), (x, -y)],
        7 => vec![(-0.4, 0.7), (0.0, 0.5), (0.4, 0.3), (-x, -0.15), (x, -0.15), (-x, -0.62), (x, -0.62)],
        8 => vec![(-x, 0.7), (x, 0.7), (-x, 0.24), (x, 0.24), (-x, -0.24), (x, -0.24), (-x, -0.7), (x, -0.7)],
        _ => vec![
            (-0.42, y),
            (0.0, y),
            (0.42, y),
            (-0.42, 0.0),
            (0.0, 0.0),
            (0.42, 0.0),
            (-0.42, -y),
            (0.0, -y),
            (0.42, -y),
        ],
    }
}

/// A suit symbol in unit coordinates (y up), as polygons to fill.
fn suit_shape(suit: Suit) -> Vec<Vec<(f32, f32)>> {
    let heart = |flip: f32| -> Vec<(f32, f32)> {
        (0..40)
            .map(|k| {
                let t = k as f32 / 40.0 * TAU;
                let x = 16.0 * t.sin().powi(3);
                let y = 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
                (x / 17.0, flip * (y + 3.0) / 17.0)
            })
            .collect()
    };
    let circle = |cx: f32, cy: f32, r: f32| -> Vec<(f32, f32)> {
        (0..20)
            .map(|k| {
                let a = k as f32 / 20.0 * TAU;
                (cx + r * a.cos(), cy + r * a.sin())
            })
            .collect()
    };
    let stem = vec![(-0.32, -0.95), (0.32, -0.95), (0.06, -0.2), (-0.06, -0.2)];
    match suit {
        Suit::Hearts => vec![heart(1.0)],
        Suit::Diamonds => vec![vec![(0.0, 1.0), (0.72, 0.0), (0.0, -1.0), (-0.72, 0.0)]],
        Suit::Spades => vec![heart(-1.0).into_iter().map(|(x, y)| (x, y + 0.25)).collect(), stem],
        Suit::Clubs => vec![
            circle(0.0, 0.42, 0.36),
            circle(-0.4, -0.12, 0.36),
            circle(0.4, -0.12, 0.36),
            circle(0.0, 0.05, 0.2),
            stem,
        ],
    }
}

fn icosahedron() -> Vec<Vec3> {
    let p = (1.0 + 5f32.sqrt()) / 2.0;
    let mut v = Vec::new();
    for a in [-1.0, 1.0] {
        for b in [-p, p] {
            v.push([0.0, a, b]);
            v.push([a, b, 0.0]);
            v.push([b, 0.0, a]);
        }
    }
    v.into_iter().map(normalise).collect()
}

fn dodecahedron() -> Vec<Vec3> {
    let p = (1.0 + 5f32.sqrt()) / 2.0;
    let q = 1.0 / p;
    let mut v = Vec::new();
    for x in [-1.0, 1.0] {
        for y in [-1.0, 1.0] {
            for z in [-1.0, 1.0] {
                v.push([x, y, z]);
            }
        }
    }
    for a in [-1.0, 1.0] {
        for b in [-1.0, 1.0] {
            v.push([0.0, a * q, b * p]);
            v.push([a * q, b * p, 0.0]);
            v.push([a * p, 0.0, b * q]);
        }
    }
    v.into_iter().map(normalise).collect()
}

fn make(kind: Kind) -> Solid {
    let ivory = Rgba::hex(0xf1ecfa);
    match kind {
        Kind::D6 => {
            let mut s = Solid::cuboid([1.0, 1.0, 1.0], 12.0, Label::Plain, Label::Plain);
            for face in &mut s.faces {
                face.value = 0;
            }
            s.number_opposites(6);
            for face in &mut s.faces {
                face.label = Label::Pips(face.value as u8);
            }
            s.inset = 0.88;
            s.colour(ivory, Rgba::hex(0x3a2d60), Rgba::hex(0x4a3a7a))
        }
        Kind::D8 => {
            let v = vec![
                [1.0, 0.0, 0.0],
                [-1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, -1.0, 0.0],
                [0.0, 0.0, 1.0],
                [0.0, 0.0, -1.0],
            ];
            let mut s = Solid::hull(v, 17.0);
            s.number_opposites(8);
            s.numbered().colour(Rgba::hex(0x4fd1b5), Rgba::hex(0x15453b), Rgba::hex(0x0d1117))
        }
        Kind::D10Tens | Kind::D10Units => {
            // A pentagonal trapezohedron: two apexes and a zigzag ring; the kites are flat when
            // the apex height is about 9.47 times the ring's offset.
            let a = 0.105;
            let h = a * 9.472;
            let mut v = vec![[0.0, h, 0.0], [0.0, -h, 0.0]];
            for k in 0..10 {
                let angle = k as f32 * PI / 5.0;
                let y = if k % 2 == 0 { a } else { -a };
                v.push([angle.cos(), y, angle.sin()]);
            }
            let ring = |k: usize| 2 + k % 10;
            let mut sets = Vec::new();
            for k in (0..10).step_by(2) {
                sets.push(vec![0, ring(k), ring(k + 1), ring(k + 2)]);
                sets.push(vec![1, ring(k + 1), ring(k + 2), ring(k + 3)]);
            }
            let mut s = Solid::new(v, sets, 16.0);
            for (k, face) in s.faces.iter_mut().enumerate() {
                // Even numbers round the top, odd round the bottom, as on real ones.
                let digit = k as u32;
                face.value = digit + 1;
                face.label = Label::Number(if kind == Kind::D10Tens {
                    format!("{}0", digit)
                } else {
                    let mut t = digit.to_string();
                    if digit == 6 || digit == 9 {
                        t.push('.');
                    }
                    t
                });
            }
            s.inset = 0.9;
            if kind == Kind::D10Tens {
                s.colour(Rgba::hex(0xe8d9b0), Rgba::hex(0x5a4a2a), Rgba::hex(0x3a1d14))
            } else {
                s.colour(Rgba::hex(0xb33a3a), Rgba::hex(0x4a1414), Rgba::hex(0xfff3e6))
            }
        }
        Kind::D12 => {
            let mut s = Solid::hull(dodecahedron(), 16.0);
            s.number_opposites(12);
            s.numbered().colour(Rgba::hex(0x7fb2ff), Rgba::hex(0x1f3a66), Rgba::hex(0x0d1117))
        }
        Kind::D20 => {
            let mut s = Solid::hull(icosahedron(), 17.0);
            s.number_opposites(20);
            s.inset = 0.92;
            s.numbered().colour(Rgba::hex(0x8f78e0), Rgba::hex(0x2b1f55), Rgba::hex(0xffffff))
        }
        Kind::Mahjong => {
            let mut s = Solid::cuboid([0.72, 0.4, 1.0], 18.0, Label::Circles(1), Label::Plain);
            s.inset = 0.95;
            for (k, face) in s.faces.iter_mut().enumerate() {
                face.colour = if k == 1 { Rgba::hex(0x2f8f6a) } else { Rgba::hex(0xf4efe2) };
                if k >= 2 {
                    face.label = Label::TileSide;
                }
            }
            s.edge = Rgba::hex(0x3b4a40);
            s.ink = Rgba::hex(0x2f6fd0);
            s
        }
        Kind::Coin => {
            let n = 26;
            let mut v = Vec::new();
            for y in [0.13f32, -0.13] {
                for k in 0..n {
                    let a = k as f32 / n as f32 * TAU;
                    v.push([a.cos(), y, a.sin()]);
                }
            }
            let mut sets = vec![(0..n).collect::<Vec<_>>(), (n..2 * n).collect()];
            for k in 0..n {
                sets.push(vec![k, (k + 1) % n, n + (k + 1) % n, n + k]);
            }
            let mut s = Solid::new(v, sets, 14.0);
            for (k, face) in s.faces.iter_mut().enumerate() {
                face.label = match k {
                    0 => Label::Heads,
                    1 => Label::Tails,
                    _ => Label::Plain,
                };
                face.value = u32::from(k == 0) + 1;
                face.up = if k < 2 { [0.0, 0.0, -1.0] } else { face.up };
                face.right = cross(face.up, face.normal);
                face.extent = 1.0;
            }
            s.inset = 1.0;
            let mut s = s.colour(Rgba::hex(0xe8b54a), Rgba::hex(0x7a5418), Rgba::hex(0xa87322));
            for face in s.faces.iter_mut().skip(2) {
                face.colour = Rgba::hex(0xc8962e);
            }
            s
        }
        Kind::Card => {
            let mut s =
                Solid::cuboid([0.7, 0.03, 1.0], 19.0, Label::Card("A", Suit::Spades), Label::CardBack);
            s.inset = 0.97;
            for (k, face) in s.faces.iter_mut().enumerate() {
                face.colour = if k == 1 { Rgba::hex(0x5a3fb0) } else { Rgba::hex(0xf7f5fb) };
            }
            s.edge = Rgba::hex(0x8a84a0);
            s
        }
    }
}

/// How the result went, for the figurines' reaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Great,
    Fine,
    Awful,
}

struct Body {
    solid: Solid,
    rest: Mat,
    begin: Point,
    end: Point,
    delay: f32,
    spin_axis: Vec3,
    spin: f32,
    coin: bool,
}

/// One pass's throw: one or two bodies, the result to pop up and how it went.
pub(crate) struct Throw {
    bodies: Vec<Body>,
    pub(crate) popup: Option<String>,
    pub(crate) outcome: Outcome,
}

/// Seconds from the throw to rest.
pub(crate) const ROLL_SECONDS: f32 = 1.75;

fn pick(seed: u64, salt: u64, n: u64) -> u64 {
    let mut x = seed ^ salt.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    x % n.max(1)
}

impl Throw {
    /// `best` makes the result the best one (the first pass always opens on a cheer).
    pub(crate) fn new(kind: Kind, seed: u64, best: bool, begin: Point, end: Point) -> Self {
        let yaw = (pick(seed, 1, 1000) as f32 / 1000.0) * TAU;
        let small_yaw = (pick(seed, 2, 1000) as f32 / 1000.0 - 0.5) * 0.7;
        let spin_axis = normalise([0.25, 0.35 * (pick(seed, 3, 2) as f32 * 2.0 - 1.0), 1.0]);
        let body = |solid: Solid, rest: Mat, begin: Point, end: Point, delay: f32, spin: f32, coin: bool| {
            Body { solid, rest, begin, end, delay, spin_axis, spin, coin }
        };
        let numbered = |sides: u32, kind: Kind| -> Self {
            let value = if best { sides } else { pick(seed, 4, u64::from(sides)) as u32 + 1 };
            let solid = make(kind);
            let rest = mul(&rot_y(yaw), &solid.rest_on(value));
            let outcome = if value == sides {
                Outcome::Great
            } else if value == 1 {
                Outcome::Awful
            } else {
                Outcome::Fine
            };
            Self {
                bodies: vec![body(solid, rest, begin, end, 0.0, 5.0 * TAU + 0.7, false)],
                popup: Some(value.to_string()),
                outcome,
            }
        };
        match kind {
            Kind::D6 => numbered(6, kind),
            Kind::D8 => numbered(8, kind),
            Kind::D12 => numbered(12, kind),
            Kind::D20 => numbered(20, kind),
            Kind::D10Tens | Kind::D10Units => {
                // Percentile: low is good.
                let (tens, units) =
                    if best { (0, 2) } else { (pick(seed, 5, 10) as u32, pick(seed, 6, 10) as u32) };
                let value = if tens == 0 && units == 0 { 100 } else { tens * 10 + units };
                let first = make(Kind::D10Tens);
                let second = make(Kind::D10Units);
                // Face values run 1..=10 for the digits 0..=9.
                let rest_a = mul(&rot_y(yaw), &first.rest_on(tens + 1));
                let rest_b = mul(&rot_y(yaw + 1.3), &second.rest_on(units + 1));
                let outcome = if value <= 5 {
                    Outcome::Great
                } else if value >= 96 {
                    Outcome::Awful
                } else {
                    Outcome::Fine
                };
                let offset = (begin.0 + 10.0, begin.1 + 16.0);
                let end_b = (end.0 - 26.0, end.1 + 10.0);
                Self {
                    bodies: vec![
                        body(first, rest_a, begin, end, 0.0, 5.0 * TAU + 0.4, false),
                        body(second, rest_b, offset, end_b, 0.14, 6.0 * TAU + 1.1, false),
                    ],
                    popup: Some(format!("{value:02}")),
                    outcome,
                }
            }
            Kind::Mahjong => {
                let mut solid = make(kind);
                let n = if best { 5 } else { pick(seed, 7, 9) as u8 + 1 };
                solid.faces[0].label = Label::Circles(n);
                let rest = rot_y(small_yaw);
                Self {
                    bodies: vec![body(solid, rest, begin, end, 0.0, 3.0 * TAU, false)],
                    popup: None,
                    outcome: Outcome::Fine,
                }
            }
            Kind::Coin => {
                let heads = best || pick(seed, 8, 2) == 0;
                let solid = make(kind);
                let rest = mul(&rot_y(small_yaw), &if heads { IDENTITY } else { rot_x(PI) });
                Self {
                    bodies: vec![body(solid, rest, begin, end, 0.0, 0.0, true)],
                    popup: Some(if heads { "Heads" } else { "Tails" }.to_owned()),
                    outcome: if heads { Outcome::Great } else { Outcome::Fine },
                }
            }
            Kind::Card => {
                let mut solid = make(kind);
                let ranks = ["A", "2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K"];
                let suits = [Suit::Spades, Suit::Hearts, Suit::Diamonds, Suit::Clubs];
                let rank = if best { 0 } else { pick(seed, 9, 13) as usize };
                let suit = suits[pick(seed, 10, 4) as usize];
                solid.faces[0].label = Label::Card(ranks[rank], suit);
                let rest = rot_y(small_yaw);
                let names = ["Ace", "2", "3", "4", "5", "6", "7", "8", "9", "10", "Jack", "Queen", "King"];
                let suit_name = match suit {
                    Suit::Spades => "spades",
                    Suit::Hearts => "hearts",
                    Suit::Diamonds => "diamonds",
                    Suit::Clubs => "clubs",
                };
                Self {
                    bodies: vec![body(solid, rest, begin, end, 0.0, 2.0 * TAU, false)],
                    popup: Some(format!("{} of {suit_name}", names[rank])),
                    outcome: if rank == 0 { Outcome::Great } else { Outcome::Fine },
                }
            }
        }
    }

    /// Where each body is `u` seconds after the throw, for sorting and drawing: ground point.
    pub(crate) fn grounds(&self, u: f32) -> Vec<(usize, Point)> {
        self.bodies
            .iter()
            .enumerate()
            .filter_map(|(k, b)| (u >= b.delay).then(|| (k, pose(b, u).0)))
            .collect()
    }

    /// Draws one body `u` seconds after the throw, shrunk by `size` while leaving.
    pub(crate) fn draw(
        &self,
        k: usize,
        c: &mut Canvas,
        u: f32,
        size: f32,
        masks: &mut Masks,
        typesetter: &mut dyn Typesetter,
    ) {
        let Some(body) = self.bodies.get(k) else { return };
        if u < body.delay || size < 0.02 {
            return;
        }
        let (ground, lift, rotation) = pose(body, u);
        let rest_height = -body.solid.lowest(&rotation) * body.solid.size * size;
        let shadow = (1.0 - lift / 90.0).max(0.25) * size;
        let footprint = body.solid.size * 1.25;
        c.fill_solid(
            &ellipse(ground.0, ground.1 + 1.0, footprint * shadow, footprint * 0.42 * shadow, c.scale),
            Rgba::hex(0x000000).alpha(0.4 * shadow),
        );
        let centre = (ground.0, ground.1 - lift - rest_height * 0.866);
        body.solid.draw(c, &rotation, centre, size, masks, typesetter);
    }

    /// Where the result pops up.
    pub(crate) fn rest_point(&self) -> Point {
        let (mut x, mut y) = (0.0, 0.0);
        for b in &self.bodies {
            x += b.end.0;
            y += b.end.1;
        }
        let n = self.bodies.len().max(1) as f32;
        (x / n, y / n)
    }
}

fn pose(body: &Body, u: f32) -> (Point, f32, Mat) {
    let u = (u - body.delay).max(0.0);
    let p = (u / ROLL_SECONDS).min(1.0);
    let travel = 1.0 - (1.0 - p).powi(2);
    let ground = (
        body.begin.0 + (body.end.0 - body.begin.0) * travel,
        body.begin.1 + (body.end.1 - body.begin.1) * travel,
    );
    let hops: &[(f32, f32, bool)] = if body.coin {
        &[(0.55, 80.0, true), (0.3, 7.0, false), (0.18, 2.0, false)]
    } else {
        &[(0.42, 70.0, true), (0.5, 24.0, false), (0.38, 10.0, false), (0.3, 3.5, false)]
    };
    let mut lift = 0.0;
    let mut start = 0.0;
    for &(length, height, falling_in) in hops {
        if u >= start && u < start + length {
            let q = (u - start) / length;
            lift = if falling_in { height * (1.0 - q * q) } else { height * 4.0 * q * (1.0 - q) };
            break;
        }
        start += length;
    }
    let rotation = if body.coin {
        // Flips on the way in, then rattles flat like a spun coin: the tilt dies away while the
        // way it leans goes round faster and faster.
        let tilt = (2.0 * TAU + 1.3) * (1.0 - p).powf(1.7);
        let tilt = if p > 0.3 { tilt.min(1.25) } else { tilt };
        let lean = 9.0 * PI * p.powi(3);
        let wobble = mul(&rot_y(lean), &mul(&rot_z(tilt), &rot_y(-lean)));
        mul(&wobble, &body.rest)
    } else {
        let roll = 1.0 - (1.0 - p).powf(1.6);
        mul(&axis_angle(body.spin_axis, body.spin * (1.0 - roll)), &body.rest)
    };
    (ground, lift, rotation)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dice_have_the_right_faces_and_opposites() {
        for (kind, faces, sides) in [
            (Kind::D6, 6, 4),
            (Kind::D8, 8, 3),
            (Kind::D10Units, 10, 4),
            (Kind::D12, 12, 5),
            (Kind::D20, 20, 3),
        ] {
            let solid = make(kind);
            assert_eq!(solid.faces.len(), faces, "{kind:?}");
            for face in &solid.faces {
                assert_eq!(face.vertices.len(), sides, "{kind:?}");
                // Every corner of a face lies in the face's plane.
                for &v in &face.vertices {
                    let off = dot(sub(solid.vertices[v], face.centre), face.normal).abs();
                    assert!(off < 1e-3, "{kind:?} face not flat: {off}");
                }
            }
            let mut values: Vec<u32> = solid.faces.iter().map(|f| f.value).collect();
            values.sort_unstable();
            assert_eq!(values, (1..=faces as u32).collect::<Vec<_>>(), "{kind:?}");
        }
    }

    #[test]
    fn a_die_comes_to_rest_showing_its_result() {
        for value in 1..=20 {
            let solid = make(Kind::D20);
            let rest = solid.rest_on(value);
            let top = solid
                .faces
                .iter()
                .max_by(|a, b| apply(&rest, a.normal)[1].total_cmp(&apply(&rest, b.normal)[1]))
                .unwrap();
            assert_eq!(top.value, value);
        }
    }
}
