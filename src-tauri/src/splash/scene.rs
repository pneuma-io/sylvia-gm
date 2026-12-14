//! What the starting window shows: Sylvia reading her notes beside a little battle map. Each pass
//! a different party of miniatures from a different kind of game hops onto the map, its boss lands
//! with a thump, something is thrown (a die, a mahjong tile, a coin, a card), and the party reacts
//! to the result. A joke message changes every few seconds underneath.
//!
//! Everything here is plain arithmetic on a pixel buffer, so it can't wait on anything slow. The
//! platform code supplies the text (as coverage masks) and puts the pixels on screen.

use super::paint::{decode_png, ellipse, sparkle, Canvas, Image, Mask, Point, Rgba};
use super::things::{mask, Kind, Masks, Outcome, Throw, ROLL_SECONDS};
use super::FIRST_START_NOTE;
use std::f32::consts::{PI, TAU};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// The scene's size in its own units. The window shows it `ZOOM` times larger at 100% scaling
/// (720 by 463 pixels).
pub(crate) const WIDTH: f32 = 560.0;
pub(crate) const HEIGHT: f32 = 360.0;
pub(crate) const ZOOM: f32 = 9.0 / 7.0;

/// Seconds each message stays up.
pub(crate) const MESSAGE_SECONDS: f64 = 3.0;
/// Seconds of one pass: one party, one throw.
pub(crate) const PASS_SECONDS: f64 = 10.0;

/// The joke messages and the cast names, shared with the page's starting overlay.
const SHARED_SOURCE: &str = include_str!("../../frontend/loading-messages.js");
/// Sylvia reading her notes: one of the approved tutorial poses the page already ships.
const SYLVIA_PNG: &[u8] = include_bytes!("../../frontend/assets/tutorial/sylvia-reading.png");

// The app's own colours (src-tauri/frontend/app.css, default theme).
const BG_PRIMARY: Rgba = Rgba::hex(0x0d1117);
const BG_SECONDARY: Rgba = Rgba::hex(0x161b22);
const TEXT_BRIGHT: Rgba = Rgba::hex(0xe6edf3);
const TEXT_DIM: Rgba = Rgba::hex(0x8b949e);
const ACCENT_BRIGHT: Rgba = Rgba::hex(0x9db5d4);
const BRAND: Rgba = Rgba::hex(0xb39dff);
const INTENT: Rgba = Rgba::hex(0xf0b85c);
const ALLY: Rgba = Rgba::hex(0x4fd1b5);
const HOSTILE: Rgba = Rgba::hex(0xff7b6e);
const INK: Rgba = Rgba::hex(0x0d1117);

/// Which text the platform should set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Font {
    /// The joke message: the app's serif, large.
    Message,
    /// Small print: the first-start note and the corner label.
    Note,
    /// Numbers on dice faces and card corners: bold sans, small.
    Number,
    /// A result that pops up over the table: bold sans, large.
    Result,
}

/// Sets text into coverage masks at the canvas's device scale.
pub(crate) trait Typesetter {
    fn mask(&mut self, text: &str, font: Font) -> Mask;
}

/// The quoted strings of one list in the shared file, one per line, in single quotes or (with an
/// apostrophe inside) double quotes: from `name = Object.freeze([` up to `]);`.
fn shared_list(name: &str) -> Vec<&'static str> {
    SHARED_SOURCE
        .lines()
        .skip_while(|line| !line.contains(&format!("{name} = Object.freeze([")))
        .skip(1)
        .take_while(|line| !line.trim_start().starts_with(']'))
        .filter_map(|line| {
            let line = line.trim();
            let line = line.strip_suffix(',').unwrap_or(line);
            let quote = line.chars().next().filter(|q| *q == '\'' || *q == '"')?;
            line.strip_prefix(quote)?.strip_suffix(quote)
        })
        .collect()
}

/// The messages, read from the shared list.
pub(crate) fn messages() -> Vec<&'static str> {
    shared_list("SylviaLoadingMessages")
}

/// The seed for one launch's orders of scenes and messages: the clock, so each start opens on a
/// different cast (any of them, of any category) and a different message.
pub(crate) fn launch_seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x5eed)
}

/// A shuffled order with no repeat until everything has shown, and never two of a group in a row
/// where that can be helped. Each message is a group of its own; each scene's group is its
/// category.
struct Order {
    groups: Vec<usize>,
    /// The first item comes from the first `opening` of the list.
    opening: usize,
    state: u64,
    shown: Vec<usize>,
}

impl Order {
    /// Messages: the window opens on one of the first two, which set the tone.
    fn messages(count: usize, seed: u64) -> Self {
        Self { groups: (0..count).collect(), opening: 2, state: seed | 1, shown: Vec::new() }
    }

    /// Scenes, grouped by category, opening on any of them.
    fn scenes(groups: Vec<usize>, seed: u64) -> Self {
        let opening = groups.len();
        Self { groups, opening, state: (seed ^ 0x005c_e4e5) | 1, shown: Vec::new() }
    }

    fn next_random(&mut self) -> u64 {
        // xorshift64*
        self.state ^= self.state >> 12;
        self.state ^= self.state << 25;
        self.state ^= self.state >> 27;
        self.state.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn at(&mut self, k: usize) -> usize {
        let count = self.groups.len();
        while self.shown.len() <= k && count > 0 {
            let mut round: Vec<usize> = (0..count).collect();
            for i in (1..round.len()).rev() {
                let j = (self.next_random() % (i as u64 + 1)) as usize;
                round.swap(i, j);
            }
            if self.shown.is_empty() {
                let pick = (self.next_random() % self.opening.clamp(1, count) as u64) as usize;
                let at = round.iter().position(|&m| m == pick).unwrap_or(0);
                round.swap(0, at);
            }
            // Take items in shuffled order, skipping one whose group just showed unless the rest
            // could then not avoid it.
            while !round.is_empty() {
                let last = self.shown.last().map(|&m| self.groups[m]);
                let at = (0..round.len())
                    .find(|&i| Some(self.groups[round[i]]) != last && self.arrangeable(&round, i))
                    .or_else(|| (0..round.len()).find(|&i| Some(self.groups[round[i]]) != last))
                    .unwrap_or(0);
                self.shown.push(round.remove(at));
            }
        }
        self.shown.get(k).copied().unwrap_or(0)
    }

    /// Whether, after taking `round[i]`, the rest can follow with no two of a group in a row.
    fn arrangeable(&self, round: &[usize], i: usize) -> bool {
        let taken = self.groups[round[i]];
        let rest = round.len() - 1;
        let mut counts = std::collections::HashMap::new();
        for (j, &m) in round.iter().enumerate() {
            if j != i {
                *counts.entry(self.groups[m]).or_insert(0usize) += 1;
            }
        }
        counts.iter().all(|(&g, &n)| if g == taken { n <= rest / 2 } else { n <= rest.div_ceil(2) })
    }
}

// ---- The casts ------------------------------------------------------------------------------

/// The map's surface for a cast.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Surface {
    Flagstones,
    Street,
    Deck,
    Felt,
    Floorboards,
    Planks,
    Dust,
    Neon,
    Vault,
    Snow,
    Grass,
}

/// The art style of a whole scene's miniatures. Only chibi is cute; the others are drawn with
/// adult proportions and a serious tone, and stand taller on the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Category {
    /// Big-headed painted figures.
    Chibi,
    /// Realistic hand-painted fantasy miniatures.
    Painted,
    /// Realistic anime collectible figures.
    Anime,
    /// Modern-era war-game miniatures.
    Military,
    /// Grim science-fiction troopers.
    Troopers,
    /// 1920s to 1940s crime miniatures.
    Noir,
}

impl Category {
    /// Hero and boss heights on the table. The realistic styles have no oversized heads, so they
    /// stand taller to read as well as chibi does.
    fn heights(self) -> (f32, f32) {
        match self {
            Category::Chibi => (58.0, 92.0),
            _ => (72.0, 104.0),
        }
    }
}

struct Cast {
    /// `<category>-<cast>`: the pictures' file names start with it, and the page's list uses it
    /// (a test checks the two lists match).
    #[cfg(test)]
    name: &'static str,
    category: Category,
    /// Four heroes, then the boss.
    figures: [&'static [u8]; 5],
    surface: Surface,
    /// What this cast throws, first time round and second.
    things: [Kind; 2],
}

macro_rules! figures {
    ($name:literal) => {
        [
            include_bytes!(concat!("../../frontend/assets/start/", $name, "-h1.png")),
            include_bytes!(concat!("../../frontend/assets/start/", $name, "-h2.png")),
            include_bytes!(concat!("../../frontend/assets/start/", $name, "-h3.png")),
            include_bytes!(concat!("../../frontend/assets/start/", $name, "-h4.png")),
            include_bytes!(concat!("../../frontend/assets/start/", $name, "-boss.png")),
        ]
    };
}

macro_rules! cast {
    ($name:literal, $category:ident, $surface:ident, $first:ident, $second:ident) => {
        Cast {
            #[cfg(test)]
            name: $name,
            category: Category::$category,
            figures: figures!($name),
            surface: Surface::$surface,
            things: [Kind::$first, Kind::$second],
        }
    };
}

const CASTS: [Cast; 34] = [
    cast!("chibi-fantasy", Chibi, Flagstones, D20, D8),
    cast!("chibi-modern", Chibi, Street, D6, Coin),
    cast!("chibi-scifi", Chibi, Deck, D12, D8),
    cast!("chibi-mob", Chibi, Felt, Mahjong, Card),
    cast!("chibi-investigators", Chibi, Floorboards, D10Tens, Card),
    cast!("chibi-pirates", Chibi, Planks, Coin, D6),
    cast!("chibi-western", Chibi, Dust, Card, Coin),
    cast!("chibi-neon", Chibi, Neon, D10Tens, D6),
    cast!("chibi-heist", Chibi, Vault, D6, Card),
    cast!("painted-fantasy", Painted, Flagstones, D20, D8),
    cast!("painted-crypt", Painted, Vault, D12, D20),
    cast!("painted-frost", Painted, Snow, D6, D20),
    cast!("painted-desert", Painted, Dust, D8, Coin),
    cast!("painted-marsh", Painted, Grass, D10Tens, D6),
    cast!("anime-fantasy", Anime, Flagstones, D20, D12),
    cast!("anime-samurai", Anime, Floorboards, Mahjong, Coin),
    cast!("anime-mecha", Anime, Deck, D12, D10Tens),
    cast!("anime-sorcery", Anime, Neon, Card, D20),
    cast!("anime-space", Anime, Deck, D8, D6),
    cast!("military-modern", Military, Dust, D6, Coin),
    cast!("military-arctic", Military, Snow, D6, D10Tens),
    cast!("military-jungle", Military, Grass, Coin, D6),
    cast!("military-desert", Military, Dust, D10Tens, D8),
    cast!("military-nearfuture", Military, Street, D12, D6),
    cast!("troopers-siege", Troopers, Dust, D6, D20),
    cast!("troopers-boarding", Troopers, Deck, D10Tens, D6),
    cast!("troopers-ash", Troopers, Dust, D20, D8),
    cast!("troopers-ice", Troopers, Snow, D12, D6),
    cast!("troopers-iron", Troopers, Vault, D8, Coin),
    cast!("noir-city", Noir, Street, Card, Coin),
    cast!("noir-docks", Noir, Planks, Coin, D6),
    cast!("noir-club", Noir, Felt, Card, Mahjong),
    cast!("noir-rumrun", Noir, Street, D6, Coin),
    cast!("noir-heist", Noir, Vault, Card, D10Tens),
];

/// Colours of a surface: two tile fills, the joins, the map's two sides and its light.
struct Look {
    tile_a: Rgba,
    tile_b: Rgba,
    join: Rgba,
    side_left: Rgba,
    side_right: Rgba,
    light: Rgba,
}

fn look(surface: Surface) -> Look {
    let h = Rgba::hex;
    match surface {
        Surface::Flagstones => Look {
            tile_a: h(0x3a4152),
            tile_b: h(0x343b4b),
            join: h(0x1a1e27),
            side_left: h(0x2b303c),
            side_right: h(0x20242e),
            light: INTENT,
        },
        Surface::Street => Look {
            tile_a: h(0x30343a),
            tile_b: h(0x2d3137),
            join: h(0x24272c),
            side_left: h(0x4a4e55),
            side_right: h(0x3a3d43),
            light: h(0x9db5d4),
        },
        Surface::Deck => Look {
            tile_a: h(0x2a3444),
            tile_b: h(0x263040),
            join: ALLY.alpha(0.55),
            side_left: h(0x1f2632),
            side_right: h(0x181e28),
            light: ALLY,
        },
        Surface::Felt => Look {
            tile_a: h(0x1f5a44),
            tile_b: h(0x1d553f),
            join: h(0x174535),
            side_left: h(0x4a2e1c),
            side_right: h(0x3a2315),
            light: INTENT,
        },
        Surface::Floorboards => Look {
            tile_a: h(0x4a3628),
            tile_b: h(0x453224),
            join: h(0x2a1d14),
            side_left: h(0x34251a),
            side_right: h(0x281c13),
            light: h(0xffd58a),
        },
        Surface::Planks => Look {
            tile_a: h(0x6b4c30),
            tile_b: h(0x65472d),
            join: h(0x3a2818),
            side_left: h(0x4a3420),
            side_right: h(0x3a2818),
            light: h(0x7fb2ff),
        },
        Surface::Dust => Look {
            tile_a: h(0x8a6a45),
            tile_b: h(0x83643f),
            join: h(0x5c442b),
            side_left: h(0x5e4429),
            side_right: h(0x4a3520),
            light: h(0xffb46a),
        },
        Surface::Neon => Look {
            tile_a: h(0x1b1833),
            tile_b: h(0x18152e),
            join: h(0xff4fd8).alpha(0.7),
            side_left: h(0x221d3d),
            side_right: h(0x18142c),
            light: h(0xff4fd8),
        },
        Surface::Vault => Look {
            tile_a: h(0x454a55),
            tile_b: h(0x2c3038),
            join: h(0x1a1c21),
            side_left: h(0x5a606c),
            side_right: h(0x464b55),
            light: h(0x9db5d4),
        },
        Surface::Snow => Look {
            tile_a: h(0xc9d4df),
            tile_b: h(0xc0ccd8),
            join: h(0x8a9bb0),
            side_left: h(0x6f8199),
            side_right: h(0x5a6a80),
            light: h(0xcfe8ff),
        },
        Surface::Grass => Look {
            tile_a: h(0x3f6a33),
            tile_b: h(0x3b642f),
            join: h(0x2c4c24),
            side_left: h(0x4a3524),
            side_right: h(0x3a2a1c),
            light: h(0xc8f08a),
        },
    }
}

// The map: a 4 by 4 diamond of tiles.
const MAP_CX: f32 = 392.0;
const MAP_TOP: f32 = 96.0;
const TILE_W: f32 = 68.0;
const TILE_H: f32 = 34.0;
const SLAB: f32 = 11.0;

fn tile_centre(i: f32, j: f32) -> Point {
    (MAP_CX + (i - j) * TILE_W / 2.0, MAP_TOP + (i + j + 1.0) * TILE_H / 2.0)
}

/// A point `(a, b)` grid units from a tile's centre, flattened vertically by `squash`.
fn on_tile(centre: Point, a: f32, b: f32, squash: f32) -> Point {
    (centre.0 + (a - b) * TILE_W / 2.0, centre.1 + (a + b) * TILE_H / 2.0 * squash)
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn hash(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2c1b_3c6d);
    x ^= x >> 12;
    (x & 0xffff) as f32 / 65535.0
}

/// A thick line as a quad.
fn stroke(c: &mut Canvas, p: Point, q: Point, width: f32, colour: Rgba) {
    let (dx, dy) = (q.0 - p.0, q.1 - p.1);
    let l = (dx * dx + dy * dy).sqrt().max(1e-3);
    let (nx, ny) = (-dy / l * width / 2.0, dx / l * width / 2.0);
    c.fill_solid(
        &[(p.0 + nx, p.1 + ny), (q.0 + nx, q.1 + ny), (q.0 - nx, q.1 - ny), (p.0 - nx, p.1 - ny)],
        colour,
    );
}

/// One tile of a surface, flattened by `squash` (1 is flat on the map, 0 is edge-on).
fn paint_tile(c: &mut Canvas, surface: Surface, i: usize, j: usize, squash: f32) {
    let l = look(surface);
    let centre = tile_centre(i as f32, j as f32);
    let corner = |a: f32, b: f32| on_tile(centre, a, b, squash);
    let diamond = [corner(-0.5, -0.5), corner(0.5, -0.5), corner(0.5, 0.5), corner(-0.5, 0.5)];
    c.fill_solid(&diamond, l.join);
    let inset = if surface == Surface::Felt { 0.495 } else { 0.47 };
    let inner = [corner(-inset, -inset), corner(inset, -inset), corner(inset, inset), corner(-inset, inset)];
    let fill = if (i + j).is_multiple_of(2) { l.tile_a } else { l.tile_b };
    let depth = |y: f32| 1.0 + 0.10 * (1.0 - ((y - MAP_TOP) / (4.0 * TILE_H)).clamp(0.0, 1.0));
    c.fill(&inner, |_, y| fill.scale(depth(y)));
    let seed = (i * 4 + j) as u32 * 17 + surface as u32 * 101;
    let dark = fill.scale(0.72);
    match surface {
        Surface::Flagstones => {
            // A crack or two, and a worn highlight on the top edges.
            stroke(c, corner(-inset, -inset), corner(inset, -inset), 0.9, fill.scale(1.25));
            if hash(seed) > 0.35 {
                let (a0, b0) = (hash(seed + 1) * 0.6 - 0.3, hash(seed + 2) * 0.6 - 0.3);
                let mid = (a0 + 0.12, b0 + hash(seed + 3) * 0.2 - 0.1);
                let end = (a0 + 0.26, b0 + hash(seed + 4) * 0.3 - 0.15);
                stroke(c, corner(a0, b0), corner(mid.0, mid.1), 0.8, dark);
                stroke(c, corner(mid.0, mid.1), corner(end.0, end.1), 0.8, dark);
            }
        }
        Surface::Street => {
            // A dashed centre line and a few specks of grit.
            if j == 1 {
                stroke(c, corner(-0.22, 0.5), corner(0.22, 0.5), 1.6, INTENT.alpha(0.75));
            }
            for k in 0..4 {
                let (a, b) = (hash(seed + k) - 0.5, hash(seed + 10 + k) - 0.5);
                c.fill_solid(
                    &ellipse(
                        corner(a * 0.8, b * 0.8).0,
                        corner(a * 0.8, b * 0.8).1,
                        0.8,
                        0.5 * squash.max(0.1),
                        c.scale,
                    ),
                    fill.scale(1.3),
                );
            }
        }
        Surface::Deck => {
            // Rivets in the corners and a vent on some plates.
            for (a, b) in [(-0.36, -0.36), (0.36, -0.36), (0.36, 0.36), (-0.36, 0.36)] {
                let p = corner(a, b);
                c.fill_solid(&ellipse(p.0, p.1, 1.1, 0.7 * squash.max(0.1), c.scale), fill.scale(1.45));
            }
            if hash(seed) > 0.6 {
                for k in 0..3 {
                    let b = -0.14 + k as f32 * 0.14;
                    stroke(c, corner(-0.18, b), corner(0.18, b), 1.0, dark);
                }
            }
        }
        Surface::Felt => {}
        Surface::Snow => {
            // Drifts packed by the wind.
            let b = hash(seed) * 0.5 - 0.25;
            stroke(c, corner(-0.32, b), corner(0.3, b - 0.06), 0.9, fill.scale(1.08));
            let p = corner(hash(seed + 1) * 0.6 - 0.3, hash(seed + 2) * 0.6 - 0.3);
            c.fill_solid(&ellipse(p.0, p.1, 1.2, 0.7 * squash.max(0.1), c.scale), dark);
        }
        Surface::Grass => {
            // Tufts.
            for k in 0..3 {
                let (a, b) = (hash(seed + k) * 0.7 - 0.35, hash(seed + 10 + k) * 0.7 - 0.35);
                let p = corner(a, b);
                for dx in [-1.4f32, 0.0, 1.4] {
                    stroke(c, p, (p.0 + dx, p.1 - 3.0 * squash.max(0.1)), 0.7, fill.scale(1.3));
                }
            }
        }
        Surface::Dust => {
            // Pebbles and a scuff of wind-blown sand.
            for k in 0..3 {
                let (a, b) = (hash(seed + k) * 0.7 - 0.35, hash(seed + 10 + k) * 0.7 - 0.35);
                let p = corner(a, b);
                c.fill_solid(&ellipse(p.0, p.1, 1.3, 0.8 * squash.max(0.1), c.scale), dark);
            }
            let b = hash(seed + 20) * 0.5 - 0.25;
            stroke(c, corner(-0.3, b), corner(0.25, b + 0.05), 0.8, fill.scale(1.18));
        }
        Surface::Neon => {
            // A circuit trace with a glowing node.
            let (a, b) = (hash(seed) * 0.5 - 0.25, hash(seed + 1) * 0.5 - 0.25);
            let cyan = Rgba::hex(0x4fe3ff).alpha(0.55);
            stroke(c, corner(-inset, b), corner(a, b), 0.8, cyan);
            stroke(c, corner(a, b), corner(a, inset), 0.8, cyan);
            let p = corner(a, b);
            c.fill_solid(&ellipse(p.0, p.1, 1.6, 1.0 * squash.max(0.1), c.scale), Rgba::hex(0x4fe3ff));
        }
        Surface::Vault => {
            // Polished marble: a soft sheen across each tile.
            stroke(c, corner(-0.3, -0.42), corner(-0.42, -0.3), 1.2, fill.scale(1.35).alpha(0.7));
            stroke(c, corner(0.05, -0.4), corner(-0.4, 0.05), 0.7, fill.scale(1.2).alpha(0.5));
        }
        Surface::Floorboards | Surface::Planks => {
            // Boards along one direction, with a nail at each end.
            let along_a = surface == Surface::Planks;
            for k in 1..3 {
                let d = -0.5 + k as f32 / 3.0;
                let (p, q) = if along_a {
                    (corner(-inset, d), corner(inset, d))
                } else {
                    (corner(d, -inset), corner(d, inset))
                };
                stroke(c, p, q, 0.9, dark);
            }
            for k in 0..3 {
                let d = -0.5 + (k as f32 + 0.5) / 3.0;
                for e in [-0.4f32, 0.4] {
                    let p = if along_a { corner(e, d) } else { corner(d, e) };
                    c.fill_solid(&ellipse(p.0, p.1, 0.8, 0.5 * squash.max(0.1), c.scale), dark.scale(0.8));
                }
            }
        }
    }
}

/// Map-wide touches painted once a surface is down.
fn paint_props(c: &mut Canvas, surface: Surface) {
    match surface {
        Surface::Snow => {
            // A boulder half buried in snow, at the front edge.
            let (x, y) = tile_centre(1.9, 3.3);
            c.fill_solid(&ellipse(x, y + 1.0, 8.0, 3.0, c.scale), INK.alpha(0.25));
            c.fill_solid(&ellipse(x, y - 3.0, 7.5, 5.0, c.scale), Rgba::hex(0x6a7280));
            c.fill_solid(&ellipse(x - 1.0, y - 6.0, 6.0, 2.4, c.scale), Rgba::hex(0xe6eef6));
        }
        Surface::Grass => {
            // A fallen log at the front edge.
            let (p, q) = (tile_centre(1.3, 3.4), tile_centre(2.5, 3.4));
            stroke(c, p, q, 5.0, Rgba::hex(0x5a4030));
            stroke(c, (p.0, p.1 - 1.2), (q.0, q.1 - 1.2), 1.2, Rgba::hex(0x7a5a40));
            c.fill_solid(&ellipse(q.0, q.1, 2.4, 2.4, c.scale), Rgba::hex(0x9a7a55));
        }
        Surface::Flagstones => {
            // An X where the treasure is.
            let (x, y) = tile_centre(0.0, 1.6);
            for (dx, dy) in [(1.0f32, 1.0f32), (1.0, -1.0)] {
                stroke(
                    c,
                    (x - dx * 6.0, y - dy * 3.0),
                    (x + dx * 6.0, y + dy * 3.0),
                    1.8,
                    HOSTILE.alpha(0.7),
                );
            }
        }
        Surface::Street => {
            // A manhole cover.
            let (x, y) = tile_centre(0.0, 1.6);
            c.fill_solid(&ellipse(x, y, 13.0, 6.5, c.scale), Rgba::hex(0x1e2125));
            c.fill_solid(&ellipse(x, y, 11.0, 5.4, c.scale), Rgba::hex(0x3a3e45));
            for k in -1..=1 {
                stroke(
                    c,
                    (x - 8.0, y + k as f32 * 1.8),
                    (x + 8.0, y + k as f32 * 1.8),
                    0.8,
                    Rgba::hex(0x24272c),
                );
            }
        }
        Surface::Deck => {
            // A glowing hatch.
            let centre = tile_centre(0.0, 1.6);
            let ring = [
                on_tile(centre, -0.3, -0.3, 1.0),
                on_tile(centre, 0.3, -0.3, 1.0),
                on_tile(centre, 0.3, 0.3, 1.0),
                on_tile(centre, -0.3, 0.3, 1.0),
            ];
            c.fill_solid(&ring, ALLY.alpha(0.35));
            let inner = [
                on_tile(centre, -0.22, -0.22, 1.0),
                on_tile(centre, 0.22, -0.22, 1.0),
                on_tile(centre, 0.22, 0.22, 1.0),
                on_tile(centre, -0.22, 0.22, 1.0),
            ];
            c.fill_solid(&inner, Rgba::hex(0x1c2533));
        }
        Surface::Felt => {
            // A gold rail round the table and a stack of chips.
            let corners = [
                tile_centre(-0.5, -0.5),
                tile_centre(3.5, -0.5),
                tile_centre(3.5, 3.5),
                tile_centre(-0.5, 3.5),
            ];
            for k in 0..4 {
                stroke(c, corners[k], corners[(k + 1) % 4], 1.6, INTENT.alpha(0.6));
            }
            let (x, y) = tile_centre(0.0, 1.6);
            for (k, colour) in
                [Rgba::hex(0xd04a3c), Rgba::hex(0xf1ecfa), Rgba::hex(0x2f6fd0), Rgba::hex(0xd04a3c)]
                    .into_iter()
                    .enumerate()
            {
                let y = y - k as f32 * 2.6;
                c.fill_solid(&ellipse(x, y + 1.3, 8.0, 3.6, c.scale), colour.scale(0.6));
                c.fill_solid(&ellipse(x, y, 8.0, 3.6, c.scale), colour);
            }
        }
        Surface::Floorboards => {
            // A chalk circle on the floor.
            let (x, y) = tile_centre(1.5, 1.5);
            let outer = ellipse(x, y, 62.0, 31.0, c.scale);
            let inner = ellipse(x, y, 59.0, 29.5, c.scale);
            let mut ring = outer.clone();
            ring.push(outer[0]);
            ring.extend(inner.iter().rev().copied());
            ring.push(*inner.last().unwrap_or(&(x, y)));
            c.fill_solid(&ring, Rgba::hex(0xf1ecfa).alpha(0.22));
            for k in 0..8 {
                let a = k as f32 / 8.0 * TAU;
                c.fill_solid(
                    &sparkle(x + a.cos() * 60.5, y + a.sin() * 30.2, 2.2),
                    Rgba::hex(0xf1ecfa).alpha(0.3),
                );
            }
        }
        Surface::Dust => {
            // A little cactus at the front edge, clear of the party.
            let (x, y) = tile_centre(1.9, 3.3);
            let green = Rgba::hex(0x4f8a4a);
            c.fill_solid(&ellipse(x, y + 1.0, 7.0, 2.6, c.scale), INK.alpha(0.3));
            stroke(c, (x, y), (x, y - 17.0), 5.0, green);
            stroke(c, (x - 6.0, y - 8.0), (x - 6.0, y - 13.0), 3.4, green);
            stroke(c, (x - 6.0, y - 8.0), (x - 1.0, y - 8.0), 3.4, green);
            stroke(c, (x + 6.0, y - 10.0), (x + 6.0, y - 15.0), 3.4, green);
            stroke(c, (x + 6.0, y - 10.0), (x + 1.0, y - 10.0), 3.4, green);
            c.fill_solid(&ellipse(x, y - 17.0, 2.5, 2.5, c.scale), green);
            stroke(c, (x - 1.0, y - 3.0), (x - 1.0, y - 15.0), 0.7, green.scale(1.35));
        }
        Surface::Neon => {
            // A glowing ring set into the floor.
            let (x, y) = tile_centre(0.0, 1.6);
            for (r, a) in [(13.0, 0.25), (11.0, 0.85)] {
                c.fill_solid(&ellipse(x, y, r, r * 0.5, c.scale), Rgba::hex(0x4fe3ff).alpha(a));
                c.fill_solid(&ellipse(x, y, r - 1.6, (r - 1.6) * 0.5, c.scale), Rgba::hex(0x18152e));
            }
        }
        Surface::Vault => {
            // Laser beams across the floor, and the vault's wheel.
            for (from, to) in [((-0.5, 1.2), (3.5, 1.9)), ((-0.5, 2.6), (3.5, 2.2))] {
                let (p, q) = (tile_centre(from.0, from.1), tile_centre(to.0, to.1));
                stroke(c, p, q, 3.2, HOSTILE.alpha(0.18));
                stroke(c, p, q, 1.0, HOSTILE.alpha(0.85));
            }
            let (x, y) = tile_centre(0.0, 1.6);
            c.fill_solid(&ellipse(x, y, 11.0, 5.5, c.scale), Rgba::hex(0x9aa3b0));
            c.fill_solid(&ellipse(x, y, 8.6, 4.3, c.scale), Rgba::hex(0x5a606c));
            for k in 0..3 {
                let a = k as f32 / 3.0 * PI;
                stroke(
                    c,
                    (x - a.cos() * 9.0, y - a.sin() * 4.5),
                    (x + a.cos() * 9.0, y + a.sin() * 4.5),
                    1.2,
                    Rgba::hex(0xc8ced8),
                );
            }
        }
        Surface::Planks => {
            // A coil of rope.
            let (x, y) = tile_centre(0.0, 1.6);
            for k in 0..3 {
                let r = 10.0 - k as f32 * 3.0;
                c.fill_solid(
                    &ellipse(x, y, r, r * 0.5, c.scale),
                    Rgba::hex(0xc9a46a).scale(1.0 - k as f32 * 0.12),
                );
                c.fill_solid(&ellipse(x, y, r - 1.2, (r - 1.2) * 0.5, c.scale), Rgba::hex(0x8a6a3a));
            }
        }
    }
}

// ---- The figures ----------------------------------------------------------------------------

/// Where each figure stands and when it moves, in seconds into the pass.
struct Slot {
    tile: (f32, f32),
    boss: bool,
    drop: f32,
    leave: f32,
    phase: f32,
}

const SLOTS: [Slot; 5] = [
    Slot { tile: (0.0, 3.0), boss: false, drop: 0.8, leave: 8.3, phase: 0.0 },
    Slot { tile: (1.2, 3.0), boss: false, drop: 1.2, leave: 8.42, phase: 1.0 },
    Slot { tile: (3.0, 1.2), boss: false, drop: 1.6, leave: 8.54, phase: 2.0 },
    Slot { tile: (3.0, 0.0), boss: false, drop: 2.0, leave: 8.66, phase: 3.0 },
    Slot { tile: (0.5, 0.5), boss: true, drop: 2.7, leave: 8.8, phase: 0.5 },
];

/// The widest a boss may stand, whatever its height: wider ones are drawn smaller.
const BOSS_MAX_WIDTH: f32 = 140.0;
/// Where the base's middle sits in each picture, as a fraction of its height.
const HERO_FOOT: f32 = 0.94;
const BOSS_FOOT: f32 = 0.932;
const BOSS_FALL: f32 = 0.5;

// The throw.
const THROW_AT: f32 = 3.8;
const THROW_LEAVE: f32 = 9.0;
const THROW_BEGIN: Point = (548.0, 252.0);
const THROW_END: Point = (398.0, 200.0);
/// Where the result pops up: the clear space right of the boss, above the nearest hero.
const POPUP_AT: Point = (486.0, 70.0);
const REACT_AT: f32 = THROW_AT + ROLL_SECONDS + 0.15;
/// Tiles flip to the new surface during the first part of a pass.
const FLIP_SECONDS: f32 = 0.75;
/// Where the table stands still with reduced motion.
const STILL_AT: f32 = 7.4;

const SYLVIA_HEIGHT: f32 = 196.0;

struct Party {
    cast: usize,
    heroes: Vec<Option<Image>>,
    boss: Option<Image>,
}

pub(crate) struct Scene {
    canvas: Canvas,
    backdrop: Vec<u32>,
    /// The current cast's table over the backdrop, painted when the cast comes up.
    base: Option<(usize, Vec<u32>)>,
    sylvia: Option<Image>,
    messages: Vec<&'static str>,
    order: Order,
    scenes: Order,
    message: Option<(usize, Mask)>,
    note: Option<Mask>,
    label: Mask,
    party: Option<Party>,
    throw: Option<(u64, Throw)>,
    masks: Masks,
    /// The current throw's result, outlined, as a picture: made once per throw.
    popup: Option<(u64, Image)>,
    seed: u64,
}

struct Pose {
    visible: bool,
    lift: f32,
    squash: f32,
    shift: f32,
    shrink: f32,
}

impl Scene {
    /// `width` and `height` are device pixels; `scale` is device pixels per logical unit.
    pub(crate) fn new(
        width: usize,
        height: usize,
        scale: f32,
        first_start: bool,
        seed: u64,
        typesetter: &mut dyn Typesetter,
    ) -> Self {
        let messages = messages();
        let sylvia = decode_png(SYLVIA_PNG).map(|image| {
            let h = (SYLVIA_HEIGHT * scale).round() as usize;
            let w = (image.width as f32 * h as f32 / image.height as f32).round() as usize;
            image.resized(w, h)
        });
        let note = first_start.then(|| typesetter.mask(FIRST_START_NOTE, Font::Note));
        let label = typesetter.mask("Starting Sylvia GM", Font::Note);
        let mut scene = Self {
            canvas: Canvas::new(width, height, scale),
            backdrop: Vec::new(),
            base: None,
            sylvia,
            order: Order::messages(messages.len(), seed),
            scenes: Order::scenes(CASTS.iter().map(|cast| cast.category as usize).collect(), seed),
            messages,
            message: None,
            note,
            label,
            party: None,
            throw: None,
            masks: Masks::new(),
            popup: None,
            seed,
        };
        scene.paint_backdrop();
        scene
    }

    /// The background and the light behind Sylvia, painted once.
    fn paint_backdrop(&mut self) {
        let c = &mut self.canvas;
        c.fill_all(|_, y| BG_PRIMARY.mix(BG_SECONDARY, y / HEIGHT));
        c.fill_all(|x, y| {
            let d = ((x - 128.0).powi(2) + ((y - 150.0) * 1.15).powi(2)).sqrt() / 150.0;
            BRAND.alpha(0.16 * (1.0 - d).max(0.0).powf(1.6))
        });
        self.backdrop = c.pixels.clone();
    }

    /// Puts the backdrop with a cast's table on the canvas; the table is painted the first time
    /// the cast comes up and kept.
    fn paint_base(&mut self, cast: usize) {
        if self.base.as_ref().map(|b| b.0) != Some(cast) {
            let surface = CASTS[cast].surface;
            let l = look(surface);
            let c = &mut self.canvas;
            c.pixels.copy_from_slice(&self.backdrop);
            c.fill_rect(MAP_CX - 240.0, 20.0, WIDTH, 270.0, |x, y| {
                let d = ((x - MAP_CX).powi(2) + ((y - 170.0) * 1.6).powi(2)).sqrt() / 220.0;
                l.light.alpha(0.08 * (1.0 - d).max(0.0).powf(1.4))
            });
            let (left, bottom, right) =
                (tile_centre(-0.5, 3.5), tile_centre(3.5, 3.5), tile_centre(3.5, -0.5));
            c.fill_solid(
                &ellipse(MAP_CX, bottom.1 + SLAB + 2.0, 2.15 * TILE_W, 15.0, c.scale),
                INK.alpha(0.35),
            );
            c.fill_solid(&[left, bottom, (bottom.0, bottom.1 + SLAB), (left.0, left.1 + SLAB)], l.side_left);
            c.fill_solid(
                &[bottom, right, (right.0, right.1 + SLAB), (bottom.0, bottom.1 + SLAB)],
                l.side_right,
            );
            for i in 0..4 {
                for j in 0..4 {
                    paint_tile(c, surface, i, j, 1.0);
                }
            }
            paint_props(c, surface);
            let mut kept = self.base.take().map(|b| b.1).unwrap_or_default();
            kept.clone_from(&c.pixels);
            self.base = Some((cast, kept));
        }
        let base = self.base.as_ref().map_or(&self.backdrop, |b| &b.1);
        self.canvas.pixels.copy_from_slice(base);
    }

    fn load_party(&mut self, cast: usize) {
        if self.party.as_ref().is_some_and(|p| p.cast == cast) {
            return;
        }
        let s = self.canvas.scale;
        let fit = |bytes: &[u8], height: f32, widest: f32| {
            decode_png(bytes).map(|image| {
                let aspect = image.width as f32 / image.height.max(1) as f32;
                let height = height.min(widest / aspect.max(0.01));
                let h = (height * s).round() as usize;
                let w = (image.width as f32 * h as f32 / image.height as f32).round() as usize;
                image.resized(w, h)
            })
        };
        let (hero_height, boss_height) = CASTS[cast].category.heights();
        let [heroes @ .., boss] = &CASTS[cast].figures;
        let heroes = heroes.iter().map(|bytes| fit(bytes, hero_height, f32::INFINITY)).collect();
        let boss = fit(boss, boss_height, BOSS_MAX_WIDTH);
        self.party = Some(Party { cast, heroes, boss });
    }

    /// Paints the frame for `t` seconds since the window opened and returns its pixels
    /// (0x00RRGGBB, rows top to bottom). With `motion` false nothing moves; the party and the
    /// message still change.
    pub(crate) fn render(&mut self, t: f64, motion: bool, typesetter: &mut dyn Typesetter) -> &[u32] {
        let pass = (t / PASS_SECONDS) as u64;
        let cast = self.scenes.at(pass as usize);
        let table_time = if motion { (t % PASS_SECONDS) as f32 } else { STILL_AT };
        let time = t as f32;
        self.paint_base(cast);
        if motion && table_time < FLIP_SECONDS + 0.3 {
            let previous = (pass > 0).then(|| CASTS[self.scenes.at(pass as usize - 1)].surface);
            self.paint_flip(previous, CASTS[cast].surface, table_time);
        }
        self.load_party(cast);
        if self.throw.as_ref().map(|(p, _)| *p) != Some(pass) {
            let kind = CASTS[cast].things[((pass / CASTS.len() as u64) % 2) as usize];
            let seed = self.seed ^ pass.wrapping_mul(0x9e37_79b9);
            self.throw = Some((pass, Throw::new(kind, seed, pass == 0, THROW_BEGIN, THROW_END)));
        }
        self.paint_motes(time, motion);
        self.paint_sylvia(time, motion);
        self.paint_table(table_time, motion, typesetter);
        self.paint_text(t, motion, typesetter);
        &self.canvas.pixels
    }

    /// The tiles turning over one by one from the last cast's surface to this one.
    fn paint_flip(&mut self, previous: Option<Surface>, next: Surface, u: f32) {
        let c = &mut self.canvas;
        let l = look(next);
        for i in 0..4 {
            for j in 0..4 {
                let q = (u - 0.05 * (i + j) as f32) / 0.3;
                if q >= 1.0 {
                    continue;
                }
                let centre = tile_centre(i as f32, j as f32);
                let gap = [
                    on_tile(centre, -0.5, -0.5, 1.0),
                    on_tile(centre, 0.5, -0.5, 1.0),
                    on_tile(centre, 0.5, 0.5, 1.0),
                    on_tile(centre, -0.5, 0.5, 1.0),
                ];
                c.fill_solid(&gap, l.side_right.scale(0.8));
                if q < 0.5 {
                    if let Some(old) = previous {
                        paint_tile(c, old, i, j, (1.0 - 2.0 * q.max(0.0)).max(0.02));
                    }
                } else {
                    paint_tile(c, next, i, j, (2.0 * q - 1.0).max(0.02));
                }
            }
        }
    }

    fn paint_motes(&mut self, t: f32, motion: bool) {
        let c = &mut self.canvas;
        for k in 0..14u32 {
            let r1 = hash(k * 3 + 1);
            let r2 = hash(k * 3 + 2);
            let r3 = hash(k * 3 + 3);
            let speed = 6.0 + 10.0 * r2;
            let rise = if motion { t * speed } else { 0.0 };
            let y = 268.0 - (r1 * 240.0 + rise) % 240.0;
            let x = 20.0 + r3 * 520.0 + if motion { (t * 0.7 + r1 * TAU).sin() * 6.0 } else { 0.0 };
            let twinkle = if motion { 0.5 + 0.5 * (t * (1.5 + r2 * 2.0) + r3 * TAU).sin() } else { 0.6 };
            let fade = smooth((268.0 - y) / 40.0) * smooth((y - 28.0) / 40.0);
            let colour = if k % 3 == 0 { INTENT } else { BRAND };
            let size = 1.6 + 2.4 * r1;
            c.fill_solid(&sparkle(x, y, size * (0.6 + 0.4 * twinkle)), colour.alpha(0.55 * twinkle * fade));
        }
    }

    fn paint_sylvia(&mut self, t: f32, motion: bool) {
        let Some(image) = &self.sylvia else { return };
        let bob = if motion { (t * TAU / 3.2).sin() } else { 0.0 };
        let h = SYLVIA_HEIGHT;
        let w = h * image.width as f32 / image.height as f32;
        let (cx, floor) = (128.0, 262.0);
        let lift = 14.0 + 5.0 * bob;
        let c = &mut self.canvas;
        let shadow = 1.0 - lift / 60.0;
        c.fill_solid(&ellipse(cx, floor, 50.0 * shadow, 7.0 * shadow, c.scale), INK.alpha(0.55 * shadow));
        c.draw_image(image, cx - w / 2.0, floor - lift - h, w, h, 1.0);
    }

    fn paint_table(&mut self, table_time: f32, motion: bool, typesetter: &mut dyn Typesetter) {
        let Some((pass, throw)) = self.throw.take() else { return };
        let outcome = throw.outcome;
        let throw_u = if motion { table_time - THROW_AT } else { ROLL_SECONDS + 1.0 };
        // Back to front: figures and thrown things sorted by where they stand.
        let mut order: Vec<(f32, Option<usize>, usize)> =
            SLOTS.iter().enumerate().map(|(k, s)| (tile_centre(s.tile.0, s.tile.1).1, None, k)).collect();
        let throw_size = if motion { 1.0 - smooth((table_time - THROW_LEAVE) / 0.3) } else { 1.0 };
        if throw_u >= 0.0 && throw_size > 0.02 {
            for (k, ground) in throw.grounds(throw_u) {
                order.push((ground.1, Some(k), 0));
            }
        }
        order.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, body, k) in order {
            match body {
                Some(b) => throw.draw(b, &mut self.canvas, throw_u, throw_size, &mut self.masks, typesetter),
                None => {
                    let slot = &SLOTS[k];
                    let pose = pose(slot, table_time, outcome, motion);
                    let image = self.party.as_ref().and_then(|p| {
                        if slot.boss {
                            p.boss.as_ref()
                        } else {
                            p.heroes.get(k).and_then(Option::as_ref)
                        }
                    });
                    if let Some(image) = image {
                        paint_figure(&mut self.canvas, slot, &pose, image);
                    }
                }
            }
        }
        if motion {
            // Sparkles where the throw lands, and as each figure leaves.
            let landed = table_time - THROW_AT - ROLL_SECONDS;
            if (0.0..0.7).contains(&landed) {
                let (x, y) = throw.rest_point();
                let colour = match outcome {
                    Outcome::Great => INTENT,
                    Outcome::Fine => BRAND,
                    Outcome::Awful => HOSTILE,
                };
                burst(&mut self.canvas, x, y - 12.0, landed / 0.7, colour);
            }
            for slot in &SLOTS {
                let u = table_time - slot.leave - 0.2;
                if (0.0..0.6).contains(&u) {
                    let (x, y) = tile_centre(slot.tile.0, slot.tile.1);
                    burst(&mut self.canvas, x, y - 30.0, u / 0.6, BRAND);
                }
            }
        }
        // The result pops up over the table.
        if let Some(text) = &throw.popup {
            let u = if motion { table_time - THROW_AT - ROLL_SECONDS - 0.05 } else { 1.0 };
            let until = THROW_LEAVE - THROW_AT - ROLL_SECONDS;
            if u >= 0.0 && u < until {
                let pop =
                    if u < 0.18 { smooth(u / 0.18) * 1.25 } else { 1.25 - 0.25 * smooth((u - 0.18) / 0.15) };
                let fade = 1.0 - smooth((u - (until - 0.3)) / 0.3);
                let colour = match outcome {
                    Outcome::Great => INTENT,
                    Outcome::Fine => TEXT_BRIGHT,
                    Outcome::Awful => HOSTILE,
                };
                let (x, y) = POPUP_AT;
                let y = y - 4.0 * smooth(u / 1.5);
                let s = self.canvas.scale;
                if self.popup.as_ref().map(|p| p.0) != Some(pass) {
                    let m = mask(&mut self.masks, typesetter, text, Font::Result);
                    // Long results shrink to fit the space beside the boss.
                    let fit = (96.0 * s / m.width.max(1) as f32).min(1.0);
                    self.popup = Some((pass, outlined(m, fit, (1.2 * s).max(1.0), colour)));
                }
                if let Some((_, badge)) = &self.popup {
                    let (w, h) = (badge.width as f32 / s * pop, badge.height as f32 / s * pop);
                    self.canvas.draw_image(badge, x - w / 2.0, y - h / 2.0, w, h, fade);
                }
            }
        }
        self.throw = Some((pass, throw));
    }

    fn paint_text(&mut self, t: f64, motion: bool, typesetter: &mut dyn Typesetter) {
        let s = self.canvas.scale;
        let k = (t / MESSAGE_SECONDS) as usize;
        if self.message.as_ref().map(|m| m.0) != Some(k) {
            let index = self.order.at(k);
            let text = self.messages.get(index).copied().unwrap_or("Starting Sylvia GM");
            self.message = Some((k, typesetter.mask(text, Font::Message)));
        }
        let local = (t - k as f64 * MESSAGE_SECONDS) as f32;
        let (alpha, rise) = if motion {
            let fade_in = smooth(local / 0.35);
            let fade_out = smooth((MESSAGE_SECONDS as f32 - local) / 0.3);
            (fade_in.min(fade_out), (1.0 - fade_in) * 7.0 - (1.0 - fade_out) * 7.0)
        } else {
            (1.0, 0.0)
        };
        let width = self.canvas.width as f32;
        if let Some((_, mask)) = &self.message {
            // Room after the text for three bouncing dots.
            let dots_w = 18.0 * s;
            let left = ((width - mask.width as f32 - dots_w) / 2.0).round();
            let top = 284.0 * s - mask.height as f32 / 2.0 + rise * s;
            self.canvas.draw_mask(mask, left as i64, top, TEXT_BRIGHT.alpha(alpha));
            let baseline = top + mask.height as f32 * 0.72;
            for d in 0..3 {
                let hop = if motion {
                    ((t as f32 * 2.2 - d as f32 * 0.16) * TAU).sin().max(0.0) * 4.0
                } else {
                    0.0
                };
                let x = (left + mask.width as f32) / s + 2.5 + d as f32 * 6.5;
                let y = baseline / s - 2.5 - hop;
                self.canvas.fill_solid(&ellipse(x, y, 2.1, 2.1, s), ACCENT_BRIGHT.alpha(alpha));
            }
        }
        if let Some(note) = &self.note {
            let left = ((width - note.width as f32) / 2.0).round() as i64;
            self.canvas.draw_mask(note, left, 326.0 * s - note.height as f32 / 2.0, TEXT_DIM);
        }
        self.canvas.draw_mask(&self.label, (16.0 * s) as i64, 12.0 * s, TEXT_DIM.alpha(0.8));
    }
}

/// The scene behind a guard, as the windows use it. The window is decoration: a fault anywhere
/// in the scene (a panic while setting it up or drawing a frame) must never stop Sylvia
/// starting, and a panic can't unwind out of the window procedure or GTK's draw callback. After
/// one, the window shows a plain still frame for good: the background, "Starting Sylvia…" and,
/// on a first start, the note. Start-up carries on untouched.
pub(crate) struct Guarded {
    scene: Option<Scene>,
    plain: Option<Vec<u32>>,
    width: usize,
    height: usize,
    scale: f32,
    first_start: bool,
}

impl Guarded {
    /// As `Scene::new`.
    pub(crate) fn new(
        width: usize,
        height: usize,
        scale: f32,
        first_start: bool,
        seed: u64,
        typesetter: &mut dyn Typesetter,
    ) -> Self {
        let scene = catch_unwind(AssertUnwindSafe(|| {
            Scene::new(width, height, scale, first_start, seed, typesetter)
        }))
        .ok();
        Self { scene, plain: None, width, height, scale, first_start }
    }

    pub(crate) fn width(&self) -> usize {
        self.width
    }

    pub(crate) fn height(&self) -> usize {
        self.height
    }

    /// As `Scene::render`; always `width` × `height` pixels.
    pub(crate) fn render(&mut self, t: f64, motion: bool, typesetter: &mut dyn Typesetter) -> &[u32] {
        let drawn = self.scene.as_mut().is_some_and(|scene| {
            catch_unwind(AssertUnwindSafe(|| {
                scene.render(t, motion, typesetter);
            }))
            .is_ok()
        });
        if drawn {
            return self.scene.as_ref().map_or(&[][..], |scene| scene.canvas.pixels.as_slice());
        }
        self.scene = None;
        if self.plain.is_none() {
            self.plain = Some(self.paint_plain(typesetter));
        }
        self.plain.as_deref().unwrap_or(&[])
    }

    /// The plain frame. If even this faults, the bare background colour.
    fn paint_plain(&self, typesetter: &mut dyn Typesetter) -> Vec<u32> {
        let (width, height, s) = (self.width, self.height, self.scale);
        let first_start = self.first_start;
        catch_unwind(AssertUnwindSafe(|| {
            let mut canvas = Canvas::new(width, height, s);
            canvas.fill_all(|_, y| BG_PRIMARY.mix(BG_SECONDARY, y / HEIGHT));
            let mut centred = |canvas: &mut Canvas, text: &str, font: Font, y: f32, colour: Rgba| {
                let mask = typesetter.mask(text, font);
                let left = ((width as f32 - mask.width as f32) / 2.0).round() as i64;
                canvas.draw_mask(&mask, left, y * s - mask.height as f32 / 2.0, colour);
            };
            centred(&mut canvas, "Starting Sylvia…", Font::Message, HEIGHT / 2.0, TEXT_BRIGHT);
            if first_start {
                centred(&mut canvas, FIRST_START_NOTE, Font::Note, HEIGHT / 2.0 + 36.0, TEXT_DIM);
            }
            canvas.pixels
        }))
        .unwrap_or_else(|_| vec![0x000d_1117; width * height])
    }
}

fn pose(slot: &Slot, table_time: f32, outcome: Outcome, motion: bool) -> Pose {
    if !motion {
        return Pose { visible: true, lift: 0.0, squash: 0.0, shift: 0.0, shrink: 1.0 };
    }
    let fall = if slot.boss { BOSS_FALL } else { 0.42 };
    let height = if slot.boss { 110.0 } else { 80.0 };
    let u = table_time - slot.drop;
    if u < 0.0 {
        return Pose { visible: false, lift: 0.0, squash: 0.0, shift: 0.0, shrink: 1.0 };
    }
    let mut lift = 0.0;
    let mut squash = 0.0;
    let mut shift = 0.0;
    if u < fall {
        let p = u / fall;
        lift = height * (1.0 - p * p);
        squash = -0.12 * p; // stretched while falling
    } else {
        let v = u - fall;
        squash += 0.24 * (-5.0 * v).exp() * (v * 14.0).cos() * if slot.boss { 1.2 } else { 1.0 };
    }
    // The heroes jump when the boss lands.
    let boss_landing = SLOTS[4].drop + BOSS_FALL;
    if !slot.boss {
        let v = table_time - boss_landing - 0.04;
        if (0.0..0.32).contains(&v) {
            lift += (v / 0.32 * PI).sin() * 9.0;
        }
    }
    // The reaction to the throw.
    let v = table_time - REACT_AT;
    let hop = |v: f32, length: f32, height: f32| {
        if (0.0..length).contains(&v) {
            (v / length * PI).sin() * height
        } else {
            0.0
        }
    };
    match (outcome, slot.boss) {
        (Outcome::Great, false) => {
            let v = v - slot.phase * 0.12;
            lift += hop(v, 0.38, 13.0) + hop(v - 0.5, 0.34, 9.0);
        }
        (Outcome::Great, true) => {
            if (0.0..0.7).contains(&v) {
                shift = (v * 55.0).sin() * 1.6;
                squash += 0.08 * (v / 0.7 * PI).sin();
            }
        }
        (Outcome::Awful, false) => {
            if (0.0..0.8).contains(&v) {
                squash += 0.16 * (v / 0.8 * PI).sin();
                shift = (v * 48.0 + slot.phase).sin() * 0.9;
            }
        }
        (Outcome::Awful, true) => lift += hop(v, 0.3, 9.0) + hop(v - 0.36, 0.3, 7.0),
        (Outcome::Fine, false) => lift += hop(v - slot.phase * 0.1, 0.34, 6.0),
        (Outcome::Fine, true) => {}
    }
    // Leaving: a hop, then a poof.
    let mut shrink = 1.0;
    let w = table_time - slot.leave;
    if w > 0.0 {
        lift += ((w / 0.3).min(1.0) * PI).sin() * 14.0;
        shrink = 1.0 - smooth((w - 0.12) / 0.22);
    }
    Pose { visible: shrink > 0.02, lift, squash, shift, shrink }
}

fn paint_figure(c: &mut Canvas, slot: &Slot, pose: &Pose, image: &Image) {
    if !pose.visible {
        return;
    }
    let (bx, by) = tile_centre(slot.tile.0, slot.tile.1);
    let bx = bx + pose.shift;
    let s = c.scale;
    let (w, h) = (image.width as f32 / s, image.height as f32 / s);
    let sy = pose.shrink * (1.0 - pose.squash);
    let sx = pose.shrink * (1.0 + pose.squash * 0.6);
    let foot = if slot.boss { BOSS_FOOT } else { HERO_FOOT };
    let shadow = (1.0 - pose.lift / 140.0).max(0.2) * pose.shrink;
    let rx = if slot.boss { 0.44 * w } else { 0.27 * w };
    c.fill_solid(&ellipse(bx, by + 1.0, rx * shadow, rx * 0.4 * shadow, s), INK.alpha(0.45 * shadow));
    let (dw, dh) = (w * sx, h * sy);
    c.draw_image(image, bx - dw / 2.0, by - pose.lift - dh * foot, dw, dh, 1.0);
}

/// Text in `colour` with a dark outline `width` device pixels wide, as a premultiplied picture:
/// the mask scaled by `fit`.
fn outlined(m: &Mask, fit: f32, width: f32, colour: Rgba) -> Image {
    let pad = width.ceil() as usize + 1;
    let (w, h) =
        ((m.width as f32 * fit).ceil() as usize + 2 * pad, (m.height as f32 * fit).ceil() as usize + 2 * pad);
    let at = |x: f32, y: f32| -> f32 {
        // Bilinear coverage at device point (x, y) of the scaled mask.
        let (mx, my) = (x / fit - 0.5, y / fit - 0.5);
        let (x0, y0) = (mx.floor(), my.floor());
        let (fx, fy) = (mx - x0, my - y0);
        let get = |x: f32, y: f32| -> f32 {
            if x < 0.0 || y < 0.0 || x >= m.width as f32 || y >= m.height as f32 {
                0.0
            } else {
                f32::from(m.coverage[y as usize * m.width + x as usize]) / 255.0
            }
        };
        let top = get(x0, y0) * (1.0 - fx) + get(x0 + 1.0, y0) * fx;
        let bottom = get(x0, y0 + 1.0) * (1.0 - fx) + get(x0 + 1.0, y0 + 1.0) * fx;
        top * (1.0 - fy) + bottom * fy
    };
    let ring: Vec<(f32, f32)> =
        (0..12).map(|k| k as f32 / 12.0 * TAU).map(|a| (a.cos() * width, a.sin() * width)).collect();
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (x as f32 + 0.5 - pad as f32, y as f32 + 0.5 - pad as f32);
            let fill = at(px, py);
            let edge = ring.iter().map(|&(dx, dy)| at(px + dx, py + dy)).fold(fill, f32::max) * 0.85;
            let a = fill + edge * (1.0 - fill);
            let ink = edge * (1.0 - fill);
            pixels.push([
                colour.r * fill + INK.r * ink,
                colour.g * fill + INK.g * ink,
                colour.b * fill + INK.b * ink,
                a,
            ]);
        }
    }
    Image::new(w, h, pixels)
}

fn burst(c: &mut Canvas, x: f32, y: f32, p: f32, colour: Rgba) {
    for k in 0..6 {
        let angle = k as f32 / 6.0 * TAU + 0.4;
        let r = 6.0 + 16.0 * smooth(p);
        let size = 3.4 * (1.0 - p);
        c.fill_solid(
            &sparkle(x + angle.cos() * r, y + angle.sin() * r * 0.7, size),
            colour.alpha(0.9 * (1.0 - p)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_message_list_is_long_enough_and_clean() {
        let list = messages();
        assert!(list.len() >= 40, "{} messages", list.len());
        assert!(list.contains(&"Finding figurines") && list.contains(&"Planning boss fights"));
        for message in &list {
            assert!(!message.is_empty() && message.len() <= 48, "{message:?}");
            assert!(!message.contains('"') && !message.contains('\\'), "{message:?}");
        }
        let mut sorted = list.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), list.len(), "a message is listed twice");
    }

    #[test]
    fn no_message_repeats_until_the_list_runs_out() {
        let count = messages().len();
        let mut order = Order::messages(count, 7);
        for round in 0..3 {
            let mut seen: Vec<usize> = (0..count).map(|k| order.at(round * count + k)).collect();
            seen.sort_unstable();
            assert_eq!(seen, (0..count).collect::<Vec<_>>());
        }
        for k in 1..3 * count {
            assert_ne!(order.at(k), order.at(k - 1));
        }
        assert!(order.at(0) < 2);
    }

    #[test]
    fn every_miniature_decodes() {
        for cast in &CASTS {
            for bytes in &cast.figures {
                let image = decode_png(bytes).expect("a miniature that decodes");
                assert!(image.width > 0 && image.height > 0, "{}", cast.name);
            }
        }
    }

    #[test]
    fn every_cast_has_four_heroes_and_a_boss_and_nothing_else_ships() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("frontend/assets/start");
        let mut files: Vec<String> = std::fs::read_dir(&folder)
            .expect("the miniatures folder")
            .map(|entry| entry.expect("a folder entry").file_name().to_string_lossy().into_owned())
            .collect();
        files.sort();
        let mut expected: Vec<String> = CASTS
            .iter()
            .flat_map(|cast| ["h1", "h2", "h3", "h4", "boss"].map(|role| format!("{}-{role}.png", cast.name)))
            .collect();
        expected.sort();
        assert_eq!(files, expected);
        // Every category but chibi has five casts; chibi keeps its nine.
        for category in
            [Category::Painted, Category::Anime, Category::Military, Category::Troopers, Category::Noir]
        {
            assert_eq!(CASTS.iter().filter(|cast| cast.category == category).count(), 5, "{category:?}");
        }
    }

    #[test]
    fn every_boss_fits_its_tile_without_the_width_cap() {
        // The cap is a safety net: the art itself is drawn compact.
        for cast in &CASTS {
            let boss = decode_png(cast.figures[4]).expect("a boss that decodes");
            let (_, height) = cast.category.heights();
            let width = boss.width as f32 * height / boss.height as f32;
            assert!(width <= BOSS_MAX_WIDTH, "{}: {width}", cast.name);
        }
    }

    #[test]
    fn the_page_lists_the_same_casts() {
        let names: Vec<&str> = CASTS.iter().map(|cast| cast.name).collect();
        assert_eq!(shared_list("SylviaStartCasts"), names);
        for cast in &CASTS {
            assert!(cast.name.starts_with(&format!("{:?}-", cast.category).to_lowercase()), "{}", cast.name);
        }
    }

    #[test]
    fn scenes_run_through_every_cast_without_a_category_twice_in_a_row() {
        let groups: Vec<usize> = CASTS.iter().map(|cast| cast.category as usize).collect();
        let count = groups.len();
        let mut openings = std::collections::HashSet::new();
        for seed in 0..40 {
            let mut order = Order::scenes(groups.clone(), seed * 7919);
            for round in 0..3 {
                let mut seen: Vec<usize> = (0..count).map(|k| order.at(round * count + k)).collect();
                seen.sort_unstable();
                assert_eq!(seen, (0..count).collect::<Vec<_>>());
            }
            for k in 1..3 * count {
                assert_ne!(groups[order.at(k)], groups[order.at(k - 1)], "seed {seed}, scene {k}");
            }
            openings.insert(order.at(0));
        }
        assert!(openings.len() > 10, "the opening scene hardly varies: {openings:?}");
    }

    #[test]
    fn a_launch_opens_on_any_cast_so_every_category_opens_about_as_often_as_its_casts_share() {
        let groups: Vec<usize> = CASTS.iter().map(|cast| cast.category as usize).collect();
        let categories = groups.iter().max().unwrap() + 1;
        assert_eq!(categories, 6);
        // Seeds as launch_seed makes them: the clock in nanoseconds, which Windows counts in steps of
        // 100 ns, so the low digits are always zero there.
        let launches = 6_800;
        let clock = 1_765_700_000_000_000_000_u64;
        let mut by_cast = vec![0_usize; CASTS.len()];
        let mut by_category = vec![0_usize; categories];
        for launch in 0..launches {
            let seed = clock + launch * 100 * 7_919;
            let first = Order::scenes(groups.clone(), seed).at(0);
            by_cast[first] += 1;
            by_category[groups[first]] += 1;
        }
        for (cast, count) in by_cast.iter().enumerate() {
            assert!(*count > 0, "{} never opens", CASTS[cast].name);
        }
        for (category, count) in by_category.iter().enumerate() {
            let casts = groups.iter().filter(|group| **group == category).count();
            let expected = launches as f64 * casts as f64 / CASTS.len() as f64;
            let share = *count as f64 / expected;
            assert!(
                (0.8..1.2).contains(&share),
                "category {category} opens {count} times, not about {expected}"
            );
        }
    }

    // ---- Whole frames, as the windows draw them ----

    /// Text masks of a plausible size for the text, or awkward ones: none at all, one pixel, or
    /// far bigger than the window.
    struct Stub {
        kind: usize,
        scale: f32,
    }

    impl Typesetter for Stub {
        fn mask(&mut self, text: &str, font: Font) -> Mask {
            let (width, height) = match self.kind {
                0 => {
                    let px = match font {
                        Font::Message => 22.0,
                        Font::Note | Font::Number => 13.0,
                        Font::Result => 24.0,
                    } * self.scale;
                    ((text.chars().count() as f32 * px * 0.55) as usize + 6, px as usize + 4)
                }
                1 => (0, 0),
                2 => (1, 1),
                _ => (5000, 400),
            };
            Mask { width, height, coverage: vec![180; width * height] }
        }
    }

    /// Display scalings players use.
    const SCALINGS: [f32; 7] = [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];

    /// The scene behind its guard, sized as the windows size it for a display scaling.
    fn window_scene(display: f32, first_start: bool, seed: u64, text: &mut Stub) -> Guarded {
        let scale = display * ZOOM;
        let (width, height) = ((WIDTH * scale).round() as usize, (HEIGHT * scale).round() as usize);
        Guarded::new(width, height, scale, first_start, seed, text)
    }

    /// One frame: the right size, and the scene didn't fault (a fault leaves the guard showing
    /// its plain frame).
    fn frame(scene: &mut Guarded, t: f64, motion: bool, text: &mut Stub) {
        let size = scene.width() * scene.height();
        assert_eq!(scene.render(t, motion, text).len(), size);
        assert!(scene.scene.is_some(), "the scene faulted at t = {t}, motion {motion}");
    }

    /// Moments in a pass that land in each phase: the tiles turning, each hero dropping in, the
    /// boss landing, the throw rolling, at rest with its result, the reaction, each figure leaving.
    const MOMENTS: [f64; 14] = [0.2, 0.6, 1.05, 1.45, 1.85, 2.35, 2.95, 4.3, 5.6, 5.9, 6.6, 8.45, 8.75, 9.95];

    fn shown_casts(scene: &Guarded) -> Vec<usize> {
        scene.scene.as_ref().map(|s| s.scenes.shown.clone()).unwrap_or_default()
    }

    /// Every cast through a whole pass at one display scaling, at the window's size for it,
    /// moving and with reduced motion (nothing moves, but the party and the message still
    /// change). Most of the time goes on making each cast's figures and table, so the
    /// reduced-motion frames share the pass with the moving ones and the cast is made once; each
    /// scaling is its own test so they run side by side.
    fn every_cast_renders_through_a_whole_pass_at(n: usize) {
        let display = SCALINGS[n];
        let mut text = Stub { kind: 0, scale: display * ZOOM };
        let mut scene = window_scene(display, n.is_multiple_of(2), 101 + 7 * n as u64, &mut text);
        let moving: Vec<f64> =
            if display == 1.0 { (0..40).map(|k| f64::from(k) * 0.25).collect() } else { MOMENTS.to_vec() };
        let mut moments: Vec<(f64, bool)> = moving.into_iter().map(|moment| (moment, true)).collect();
        moments.extend([0.0, 4.0, 9.9].map(|moment| (moment, false)));
        moments.sort_by(|a, b| a.0.total_cmp(&b.0));
        // The first round of passes shows every cast once.
        for pass in 0..CASTS.len() {
            for &(moment, motion) in &moments {
                frame(&mut scene, pass as f64 * PASS_SECONDS + moment, motion, &mut text);
            }
        }
        let mut shown = shown_casts(&scene);
        shown.sort_unstable();
        shown.dedup();
        assert_eq!(shown.len(), CASTS.len(), "not every cast came up at {display}");
    }

    #[test]
    fn every_cast_renders_at_100_percent_scaling() {
        // One test below for each of SCALINGS.
        assert_eq!(SCALINGS.len(), 7, "add a test for the new scaling");
        every_cast_renders_through_a_whole_pass_at(0);
    }

    #[test]
    fn every_cast_renders_at_125_percent_scaling() {
        every_cast_renders_through_a_whole_pass_at(1);
    }

    #[test]
    fn every_cast_renders_at_150_percent_scaling() {
        every_cast_renders_through_a_whole_pass_at(2);
    }

    #[test]
    fn every_cast_renders_at_175_percent_scaling() {
        every_cast_renders_through_a_whole_pass_at(3);
    }

    #[test]
    fn every_cast_renders_at_200_percent_scaling() {
        every_cast_renders_through_a_whole_pass_at(4);
    }

    #[test]
    fn every_cast_renders_at_250_percent_scaling() {
        every_cast_renders_through_a_whole_pass_at(5);
    }

    #[test]
    fn every_cast_renders_at_300_percent_scaling() {
        every_cast_renders_through_a_whole_pass_at(6);
    }

    #[test]
    fn every_thrown_object_and_result_renders() {
        // The two percentile dice are thrown together, so D10Tens covers D10Units.
        let kinds =
            [Kind::D6, Kind::D8, Kind::D10Tens, Kind::D12, Kind::D20, Kind::Mahjong, Kind::Coin, Kind::Card];
        let mut text = Stub { kind: 0, scale: ZOOM };
        let mut scene = window_scene(1.0, false, 3, &mut text);
        frame(&mut scene, 0.0, true, &mut text);
        for kind in kinds {
            let mut seen = std::collections::HashSet::new();
            for seed in 0..400u64 {
                let throw =
                    Throw::new(kind, seed.wrapping_mul(0x9e37_79b9), seed == 0, THROW_BEGIN, THROW_END);
                // Each new result once; mahjong tiles have no popup, so the first forty throws.
                let result = throw.popup.clone().unwrap_or_else(|| format!("tile {seed}"));
                if (kind == Kind::Mahjong && seed >= 40) || !seen.insert(result) {
                    continue;
                }
                if let Some(s) = scene.scene.as_mut() {
                    s.throw = Some((0, throw));
                    s.popup = None;
                }
                for moment in [4.3, 5.6, 6.2, 8.95] {
                    frame(&mut scene, moment, true, &mut text);
                }
            }
            let want = match kind {
                Kind::D6 => 6,
                Kind::D8 => 8,
                Kind::D12 => 12,
                Kind::D20 => 20,
                Kind::Coin => 2,
                Kind::Card => 13,
                Kind::D10Tens | Kind::D10Units => 50,
                Kind::Mahjong => 40,
            };
            assert!(seen.len() >= want, "{kind:?}: only {} results came up", seen.len());
        }
    }

    #[test]
    fn awkward_text_long_runs_and_both_starts_render() {
        for kind in 0..4 {
            for first_start in [false, true] {
                for start in [0.0, 3600.0, 86_400.0] {
                    let mut text = Stub { kind, scale: 1.75 * ZOOM };
                    let mut scene = window_scene(1.75, first_start, 5 + kind as u64, &mut text);
                    for k in 0..12 {
                        frame(&mut scene, start + f64::from(k) * 0.83, true, &mut text);
                    }
                    frame(&mut scene, start + 11.0, false, &mut text);
                }
            }
        }
        // A computer that slept for a week with the window up.
        let mut text = Stub { kind: 0, scale: ZOOM };
        let mut scene = window_scene(1.0, true, 9, &mut text);
        frame(&mut scene, 0.0, true, &mut text);
        frame(&mut scene, 7.0 * 86_400.0, true, &mut text);
        frame(&mut scene, 7.0 * 86_400.0 + 0.5, false, &mut text);
    }

    #[test]
    fn a_fault_in_the_scene_leaves_a_plain_frame() {
        let mut text = Stub { kind: 0, scale: ZOOM };
        let mut scene = window_scene(1.0, true, 1, &mut text);
        // Break the scene as a fault might: the next cast is one that doesn't exist.
        if let Some(s) = scene.scene.as_mut() {
            s.scenes.groups.clear();
            s.scenes.shown = vec![usize::MAX];
        }
        let size = scene.width() * scene.height();
        assert_eq!(scene.render(0.0, true, &mut text).len(), size);
        assert!(scene.scene.is_none(), "the fault was not caught");
        let plain = scene.render(1.0, true, &mut text).to_vec();
        assert_eq!(plain.len(), size);
        // The plain frame stays: no retry of the scene.
        assert_eq!(scene.render(2.0, true, &mut text), plain.as_slice());
        assert!(scene.scene.is_none());
    }
}
