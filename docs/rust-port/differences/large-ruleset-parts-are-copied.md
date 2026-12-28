# A customised ruleset can take over the parts of a large installed one

- Part: Builder
- Why: the Builder copied a file from an installed ruleset only up to 8 MiB, and SRD Lite's rules file is 15 MB.
  Publishing refused a copied record past 2 MiB, and SRD Lite's was at 86% of that.
- Test: `crates/sylvia-agent/tests/large_library_source.rs`
  (`a_large_record_and_rules_file_are_copied_and_published`);
  `crates/sylvia-app/src/package_runtime_room_tests.rs`

The Builder copies any file an installed package may hold, up to 64 MiB, and publishes a record of up to 8 MiB.
What its model is sent for one look into a file stays at 32,000 characters at most. The Builder's compact
source, which its model writes itself, stays at 2 MiB.
