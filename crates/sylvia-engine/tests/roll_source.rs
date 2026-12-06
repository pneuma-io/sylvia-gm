//! `sylvia_engine::dice::install_roll_source`: a process-wide scripted roll source, Python's
//! `dice.use_roll_source` for the Ruleset test worker.
//!
//! Its own test binary, so that no other test's rolls can see a source installed here; the tests
//! below also take turns, because the slot is the process's.

use std::sync::{Arc, Mutex, MutexGuard};
use sylvia_engine::dice::{install_roll_source, Dice, RollSource, RollSourceAlreadyInstalled};
use sylvia_engine::dice_stream::DiceStream;
use sylvia_engine::error::{EngineError, EngineResult};

static TURN: Mutex<()> = Mutex::new(());

fn turn() -> MutexGuard<'static, ()> {
    TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Scripted one-based faces, as the Ruleset test runner's `ScenarioDice` supplies them, with the
/// calls it saw kept for the test to read.
#[derive(Clone, Default)]
struct Script {
    faces: Arc<Mutex<Vec<i128>>>,
    calls: Arc<Mutex<Vec<(i128, i128)>>>,
}

impl Script {
    fn of(faces: &[i128]) -> Self {
        Self { faces: Arc::new(Mutex::new(faces.iter().rev().copied().collect())), ..Self::default() }
    }

    fn calls(&self) -> Vec<(i128, i128)> {
        self.calls.lock().unwrap().clone()
    }
}

impl RollSource for Script {
    fn randint(&mut self, a: i128, b: i128) -> EngineResult<i128> {
        self.calls.lock().unwrap().push((a, b));
        match self.faces.lock().unwrap().pop() {
            Some(face) => Ok(a + face - 1),
            None => Err(EngineError::value("The game requested more rolls than the scenario supplies.")),
        }
    }
}

fn seeded() -> Dice {
    Dice::with_default(DiceStream::from_i128(2024))
}

#[test]
fn a_fresh_dice_rolls_the_installed_faces() {
    let _turn = turn();
    let script = Script::of(&[17, 3]);
    let guard = install_roll_source(Box::new(script.clone())).unwrap();
    let mut dice = Dice::new();
    assert_eq!(dice.roll(20, 1, 0).unwrap().results, vec![17]);
    assert_eq!(dice.randint(0, 5).unwrap(), 2, "a zero-based table draw takes face 3 as index 2");
    assert_eq!(script.calls(), vec![(1, 20), (0, 5)]);
    drop(guard);
}

#[test]
fn a_dice_made_before_the_install_reads_it_too() {
    // Python reads `_roll_source` on every roll, not when a stream is made.
    let _turn = turn();
    let mut dice = seeded();
    let guard = install_roll_source(Box::new(Script::of(&[6]))).unwrap();
    assert_eq!(dice.roll(6, 1, 0).unwrap().results, vec![6]);
    drop(guard);
}

#[test]
fn an_exhausted_script_fails_the_roll_with_its_own_error() {
    let _turn = turn();
    let guard = install_roll_source(Box::new(Script::of(&[4]))).unwrap();
    let mut dice = Dice::new();
    let error = dice.roll(4, 2, 0).unwrap_err();
    assert_eq!(error, EngineError::value("The game requested more rolls than the scenario supplies."));
    drop(guard);
}

#[test]
fn a_seeded_tool_keeps_the_scripted_source() {
    // A seeded tool's rolls come from the scripted source. `seeded_rolls` also skips its own
    // stream while a source is in force (`if seed is None or _roll_source.get() is not None:
    // yield`), but that cannot be seen: the source answers before any tool stream would, and a
    // tool stream's seed never reaches the default stream, in Python as here.
    let _turn = turn();
    let guard = install_roll_source(Box::new(Script::of(&[9]))).unwrap();
    let mut dice = seeded();
    let face = dice.seeded_rolls(Some(7), |dice| dice.roll(20, 1, 0).unwrap().results);
    assert_eq!(face, vec![9]);
    drop(guard);
}

#[test]
fn a_local_roll_source_wins_over_the_installed_one() {
    let _turn = turn();
    let guard = install_roll_source(Box::new(Script::of(&[1]))).unwrap();
    let mut dice = Dice::new();
    let (face, _) =
        dice.use_roll_source(Box::new(Script::of(&[5])), |dice| dice.roll(6, 1, 0).unwrap().results);
    assert_eq!(face, vec![5]);
    assert_eq!(dice.roll(6, 1, 0).unwrap().results, vec![1], "the installed source is next");
    drop(guard);
}

#[test]
fn a_second_install_is_refused_while_one_is_held() {
    let _turn = turn();
    let guard = install_roll_source(Box::new(Script::of(&[]))).unwrap();
    assert_eq!(install_roll_source(Box::new(Script::of(&[]))).err(), Some(RollSourceAlreadyInstalled));
    drop(guard);
    let again = install_roll_source(Box::new(Script::of(&[]))).expect("free again once the guard is gone");
    drop(again);
}

#[test]
fn the_source_comes_back_and_the_streams_are_unchanged_after() {
    let _turn = turn();
    let script = Script::of(&[2, 2]);
    let guard = install_roll_source(Box::new(script.clone())).unwrap();
    Dice::new().roll(8, 1, 0).unwrap();
    let mut back = guard.into_source();
    assert_eq!(back.randint(1, 8).unwrap(), 2, "the same source, with its script where it was");
    assert_eq!(script.calls(), vec![(1, 8), (1, 8)]);
    // Uninstalled: a seeded stream rolls exactly what it rolls without any install.
    let mut before = seeded();
    let expected: Vec<i64> = (0..20).map(|_| before.randint(1, 20).unwrap()).collect();
    let mut after = seeded();
    assert_eq!((0..20).map(|_| after.randint(1, 20).unwrap()).collect::<Vec<_>>(), expected);
    let mut tool = seeded();
    tool.seeded_rolls(Some(7), |dice| dice.roll(20, 1, 0).unwrap());
    assert_eq!(tool.get_seed(), None, "a tool frame's seed never reaches the default stream");
}

#[test]
fn dropping_the_guard_uninstalls() {
    let _turn = turn();
    drop(install_roll_source(Box::new(Script::of(&[20]))).unwrap());
    let mut expected = seeded();
    let mut dice = seeded();
    assert_eq!(dice.randint(1, 20).unwrap(), expected.randint(1, 20).unwrap());
}

#[test]
fn rolls_on_another_thread_read_it() {
    // Mechanics run on `spawn_blocking` threads and the store thread.
    let _turn = turn();
    let guard = install_roll_source(Box::new(Script::of(&[12]))).unwrap();
    let face = std::thread::spawn(|| Dice::new().roll(12, 1, 0).unwrap().results).join().unwrap();
    assert_eq!(face, vec![12]);
    drop(guard);
}
