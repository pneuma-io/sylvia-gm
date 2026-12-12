//! A recorded body cut differently: where the network splits a stream must not change what the
//! transport makes of it, so each recorded stream is replayed one byte at a time and at random
//! cuts, and must still match the recording.

use proptest::prelude::*;
use proptest::sample::Index;
use serde_json::Value;

/// The scenario's body as recorded, base64 pieces decoded.
pub fn recorded(scenario: &Value, b64: fn(&str) -> Vec<u8>) -> Vec<Vec<u8>> {
    scenario["pieces"].as_array().unwrap().iter().map(|piece| b64(piece.as_str().unwrap())).collect()
}

/// The same body, one byte per piece.
pub fn bytewise(pieces: &[Vec<u8>]) -> Vec<Vec<u8>> {
    pieces.concat().chunks(1).map(<[u8]>::to_vec).collect()
}

/// The same body cut at the given points (in any order; repeats and the ends are ignored).
pub fn cut(pieces: &[Vec<u8>], cuts: &[Index]) -> Vec<Vec<u8>> {
    let body = pieces.concat();
    if body.is_empty() {
        return Vec::new();
    }
    let mut points: Vec<usize> =
        cuts.iter().map(|cut| cut.index(body.len())).filter(|&point| point > 0).collect();
    points.sort_unstable();
    points.dedup();
    let mut start = 0;
    let mut out = Vec::new();
    for point in points {
        out.push(body[start..point].to_vec());
        start = point;
    }
    out.push(body[start..].to_vec());
    out
}

/// A scenario (an index into the list) and up to 16 cut points.
pub fn scenario_and_cuts() -> impl Strategy<Value = (Index, Vec<Index>)> {
    (any::<Index>(), prop::collection::vec(any::<Index>(), 0..16))
}
