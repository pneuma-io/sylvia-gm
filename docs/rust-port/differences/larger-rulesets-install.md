# A ruleset may be twice as large

- Part: Rulesets, packages and other content
- Why: a ruleset stopped installing when its rules file passed 16 MiB, or 600,000 values once its parameter
  declarations are filled in. SRD Lite was close to both, so an update that only added more rules could have
  failed to install. The limits are there for broken and hostile files, not for large ones.
- Test: `crates/sylvia-app/tests/large_ruleset.rs` (`a_large_ruleset_installs_plays_and_travels`,
  `a_ruleset_past_either_limit_is_refused`); `crates/sylvia-app/src/package_runtime_room_tests.rs`

A rules file may hold 32 MiB and 1,200,000 values. All the files of a ruleset the Builder makes may hold 64 MiB
together, where it was 32. One past a limit is refused with the same sentence as before. The rulesets that come
with Sylvia have to leave a tenth of both limits free, or the ordinary tests fail.
