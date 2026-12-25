//! Placement on a lattice: the nearest free place among points a fixed step apart.
//!
//! The query gives the step, where the lattice starts, the width of the space that must be free
//! and the spaces already taken. Nothing here knows what a creature or its size is. The answer
//! comes from a finite list of places in a fixed order, so it is the same everywhere.

use super::convex::V3;
use super::engine::{
    clean, matches_metadata, provenance, sweep_enters_solid, vec3, with, CompiledScene, Shape, ShapeKind,
    SpatialObject, TOUCH,
};
use super::kind::{ObjectKind, QueryKind};
use crate::float_math::dist;
use serde_json::json;
use std::cmp::Ordering;
use sylvia_base::{Json, JsonMap};

/// How far off a whole step a place's number may be before the next one is meant.
const WHOLE: f64 = 1e-9;
/// How far beside a way it is tried again, to tell a gap from two solids that only touch.
const HAIR: f64 = 1e-5;

/// The lattice's places within `reach` of `origin` on each axis, nearest first. Equally near
/// places go by how near they are to `toward`, then by the higher first and second coordinate.
/// `None` when there are more than `maximum`.
fn places(
    step: f64,
    offset: [f64; 2],
    origin: V3,
    reach: f64,
    toward: Option<[f64; 2]>,
    maximum: usize,
) -> Option<Vec<V3>> {
    let range = |axis: usize| {
        let first = ((origin[axis] - reach - offset[axis]) / step - WHOLE).ceil();
        let last = ((origin[axis] + reach - offset[axis]) / step + WHOLE).floor();
        (first, (last - first + 1.0).max(0.0))
    };
    let ((first_x, count_x), (first_y, count_y)) = (range(0), range(1));
    if count_x * count_y > maximum as f64 {
        return None;
    }
    let mut places = Vec::new();
    for x in 0..count_x as usize {
        for y in 0..count_y as usize {
            places.push([
                clean(offset[0] + (first_x + x as f64) * step),
                clean(offset[1] + (first_y + y as f64) * step),
                origin[2],
            ]);
        }
    }
    let key = |place: &V3| {
        let near = clean(dist(&place[..2], &origin[..2]));
        (near, toward.map_or(0.0, |point| clean(dist(&place[..2], &point))))
    };
    let numbers = |a: f64, b: f64| a.partial_cmp(&b).unwrap_or(Ordering::Equal);
    places.sort_by(|a, b| {
        let (first, second) = (key(a), key(b));
        numbers(first.0, second.0)
            .then_with(|| numbers(first.1, second.1))
            .then_with(|| numbers(b[0], a[0]))
            .then_with(|| numbers(b[1], a[1]))
    });
    Some(places)
}

/// Whether the top of one of `surfaces` lies right under `point`.
fn stands(surfaces: &[&SpatialObject], point: V3) -> bool {
    surfaces.iter().any(|item| {
        let shape = &item.shape;
        (shape.upper[2] - point[2]).abs() <= WHOLE
            && match (shape.kind, shape.center, shape.radius) {
                (ShapeKind::Cylinder, Some(center), Some(radius)) => {
                    dist(&center[..2], &point[..2]) <= radius + WHOLE
                }
                _ => (0..2).all(|i| shape.lower[i] - WHOLE <= point[i] && point[i] <= shape.upper[i] + WHOLE),
            }
    })
}

/// A space that is taken: a square about where a body stands, as high as the body.
struct Taken {
    lower: V3,
    upper: V3,
}

fn kind(solid: &SpatialObject) -> &'static str {
    if solid.kind == ObjectKind::Geometry {
        "geometry"
    } else {
        "entity"
    }
}

/// Whether a line of this height between two points enters `solid`.
fn on_line(solid: &SpatialObject, from: V3, to: V3, height: f64) -> bool {
    let thin = Shape::bounds(ShapeKind::Box, from, from);
    sweep_enters_solid(&thin, &solid.shape, from, to, [0.0; 2], height)
}

/// Everything a place is tested against.
struct Tests<'s> {
    scene: &'s CompiledScene,
    mover: &'s SpatialObject,
    origin: V3,
    /// Where a way starts: the origin, or a hair from it on the side the query names.
    start: V3,
    half_width: f64,
    half_extents: [f64; 2],
    height: f64,
    solids: Vec<&'s SpatialObject>,
    /// The solids a way must not cross: all of them, but for those a query `from_inside` starts in.
    walls: Vec<&'s SpatialObject>,
    taken: Vec<Taken>,
    /// The surfaces a place must lie on; empty when any place will do.
    surfaces: Vec<&'s SpatialObject>,
}

impl Tests<'_> {
    /// The first solid that the body meets at `place`, with its own outline.
    fn fills(&self, place: V3) -> Option<&'static str> {
        let (shape, half) = (&self.mover.shape, self.half_extents);
        self.solids
            .iter()
            .find(|solid| sweep_enters_solid(shape, &solid.shape, place, place, half, self.height))
            .map(|solid| kind(solid))
    }

    /// The first solid on a line as high as the body between two points.
    fn crosses(&self, from: V3, to: V3) -> Option<&'static str> {
        self.walls.iter().find(|solid| on_line(solid, from, to, self.height)).map(|solid| kind(solid))
    }

    /// The solid across the way straight to `place`. A way with a solid close on both sides
    /// leads through where two of them touch, so it is no way.
    fn across(&self, place: V3) -> Option<&'static str> {
        let start = self.start;
        if let Some(solid) = self.crosses(start, place) {
            return Some(solid);
        }
        let way = [place[0] - start[0], place[1] - start[1]];
        let length = dist(&place[..2], &start[..2]);
        if length <= 4.0 * HAIR {
            return None;
        }
        let [x, y] = way.map(|part| part / length * HAIR);
        // It begins a little on, so that a corner the point stands in is not in the way.
        let beside = |side: f64| {
            let moved =
                |point: V3, on: f64| [point[0] + on * x - side * y, point[1] + on * y + side * x, point[2]];
            self.crosses(moved(start, 2.0), moved(place, 0.0))
        };
        beside(1.0).and_then(|solid| beside(-1.0).map(|_| solid))
    }

    /// What keeps the mover from `place`, or `None` when it is free.
    fn blocked_by(&self, place: V3) -> Option<&'static str> {
        let (scene, half) = (self.scene, self.half_width);
        let outside = (0..2).any(|i| {
            let out = |extent: f64| {
                place[i] - extent < scene.lower[i] - TOUCH || place[i] + extent > scene.upper[i] + TOUCH
            };
            out(half) || out(self.half_extents[i])
        });
        if outside {
            return Some("bounds");
        }
        if let Some(solid) = self.across(place).or_else(|| self.fills(place)) {
            return Some(solid);
        }
        let lower = [place[0] - half, place[1] - half, place[2]];
        let upper = [place[0] + half, place[1] + half, place[2] + self.height];
        let overlaps = |space: &Taken| {
            (0..3).all(|i| space.lower[i] + TOUCH < upper[i] && lower[i] + TOUCH < space.upper[i])
        };
        if self.taken.iter().any(overlaps) {
            return Some("entity");
        }
        (!self.surfaces.is_empty() && !stands(&self.surfaces, place)).then_some("surface")
    }
}

fn pair(value: &Json) -> [f64; 2] {
    [0, 1].map(|i| value[i].as_f64().expect("an admitted number"))
}

/// The answer to an admitted placement query that names a `lattice`.
pub(crate) fn resolve_lattice(scene: &CompiledScene, query: &JsonMap) -> JsonMap {
    let number = |value: &Json| value.as_f64().expect("an admitted number");
    let entity = |id: &Json| {
        scene
            .objects
            .iter()
            .find(|item| item.kind == ObjectKind::Entity && Some(item.id.as_str()) == id.as_str())
            .expect("an admitted entity")
    };
    let lattice = &query["lattice"];
    let origin = vec3(&query["origin"]);
    let maximum = query["max_candidates"].as_u64().expect("an admitted limit") as usize;
    let answer = |supported: bool, reason: &str, examined: usize, blocked_by: Option<&str>| {
        with(
            provenance(scene, QueryKind::Placement),
            json!({
                "supported": supported, "found": false, "position": null, "distance": null,
                "reason": reason, "examined": examined, "blocked_by": blocked_by,
            }),
        )
    };
    let Some(places) = places(
        number(&lattice["step"]),
        pair(&lattice["offset"]),
        origin,
        number(&lattice["reach"]),
        lattice.get("toward").map(pair),
        maximum,
    ) else {
        return answer(false, "candidate_limit", 0, Some("places"));
    };
    let mover = entity(&query["moving_entity_id"]);
    let taken: Vec<(&SpatialObject, f64)> = lattice["taken"]
        .as_array()
        .expect("admitted spaces")
        .iter()
        .map(|space| (entity(&space["entity_id"]), number(&space["width"]) / 2.0))
        .collect();
    let left_out: Vec<&str> = query["exclude_entity_ids"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Json::as_str)
        .chain(taken.iter().map(|(item, _)| item.id.as_str()))
        .chain([mover.id.as_str()])
        .collect();
    let without: Vec<&str> =
        lattice["without_geometry"].as_array().into_iter().flatten().filter_map(Json::as_str).collect();
    let there =
        |item: &SpatialObject| item.kind != ObjectKind::Geometry || !without.contains(&item.id.as_str());
    let solids = scene.objects.iter().filter(|item| {
        item.active
            && item.blocks_movement
            && there(item)
            && (item.kind != ObjectKind::Entity || !left_out.contains(&item.id.as_str()))
            && matches_metadata(item, Some(&query["metadata_filter"]))
    });
    // A place must lie on a surface only when the point asked for does.
    let surfaces: Vec<&SpatialObject> = match lattice.get("surface") {
        None => Vec::new(),
        Some(selector) => scene
            .objects
            .iter()
            .filter(|item| {
                item.kind == ObjectKind::Geometry
                    && item.active
                    && item.blocks_movement
                    && there(item)
                    && matches_metadata(item, Some(selector))
            })
            .collect(),
    };
    let (lower, upper) = (mover.shape.lower, mover.shape.upper);
    let mut tests = Tests {
        scene,
        mover,
        origin,
        start: origin,
        half_width: number(&lattice["width"]) / 2.0,
        half_extents: [0, 1].map(|i| (upper[i] - lower[i]) / 2.0),
        height: lattice.get("height").map_or(upper[2] - lower[2], number),
        solids: solids.collect(),
        walls: Vec::new(),
        taken: taken
            .iter()
            .map(|(item, half)| {
                let middle = [0, 1].map(|i| (item.shape.lower[i] + item.shape.upper[i]) / 2.0);
                Taken {
                    lower: [middle[0] - half, middle[1] - half, item.shape.lower[2]],
                    upper: [middle[0] + half, middle[1] + half, item.shape.upper[2]],
                }
            })
            .collect(),
        surfaces: if stands(&surfaces, origin) { surfaces } else { Vec::new() },
    };
    let top = [origin[0], origin[1], origin[2] + tests.height];
    if (0..3).any(|i| origin[i] < scene.lower[i] - TOUCH || top[i] > scene.upper[i] + TOUCH) {
        return answer(true, "no_placement", 0, Some("bounds"));
    }
    let (inside, walls): (Vec<&SpatialObject>, Vec<&SpatialObject>) =
        tests.solids.iter().copied().partition(|solid| on_line(solid, origin, origin, tests.height));
    if !inside.is_empty() && lattice.get("from_inside") != Some(&Json::Bool(true)) {
        return answer(true, "no_placement", 0, Some("origin"));
    }
    tests.walls = walls;
    // A point where solids meet is on every side of them; the one named says which is meant.
    if let Some(toward) = lattice.get("toward").map(pair) {
        let far = dist(&toward, &origin[..2]);
        if far > 4.0 * HAIR {
            let near = |i: usize| origin[i] + (toward[i] - origin[i]) / far * 4.0 * HAIR;
            let start = [near(0), near(1), origin[2]];
            if tests.crosses(start, start).is_none() {
                tests.start = start;
            }
        }
    }
    let mut nearest = None;
    for (index, place) in places.iter().enumerate() {
        match tests.blocked_by(*place) {
            Some(blocker) => {
                nearest.get_or_insert(blocker);
            }
            None => {
                return with(
                    answer(true, "placed", index + 1, None),
                    json!({
                        "found": true, "position": place,
                        "distance": clean(dist(&place[..2], &origin[..2])),
                    }),
                );
            }
        }
    }
    answer(true, "no_placement", places.len(), nearest.or(Some("reach")))
}
