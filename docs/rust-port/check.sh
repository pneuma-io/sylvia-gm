#!/usr/bin/env bash
# Sylvia GM's complete check run. Run from anywhere inside the checkout, on Linux or in Git Bash
# on Windows. It needs cargo (the pinned toolchain), Node.js and the locked Playwright in
# tests/node_modules (`npm ci` there; scripts/setup_linux_dev.sh sets a Linux machine up). It
# uses no Python.
#
#   docs/rust-port/check.sh                  every part below, one after another
#   docs/rust-port/check.sh --share I/N      only the parts of share I of N, for a run split
#                                            across N machines (each part belongs to one share)
#   docs/rust-port/check.sh --part NAME ...  only the named parts
#   docs/rust-port/check.sh --list           the parts and the share each belongs to, for --share N
#   docs/rust-port/check.sh --part $(cargo xtask affected)
#                                            only the parts a change since origin/main needs
#   SYLVIA_CHECK_SLOW=1 docs/rust-port/check.sh  also the sessions that wait minutes on real
#                                            timers (webui-remote-capacity)
#
# The parts:
#   lint                 rustfmt and clippy on every crate and on the desktop host (src-tauri),
#                        the import-cycle guard (`cargo xtask cycles`), the loads of a whole
#                        campaign or chat (`cargo xtask whole-reads`), the ratchet (`cargo xtask
#                        ratchet`), the shipped owner's feature gates (`cargo xtask
#                        owner-features`), the allowed dependencies between workspace crates
#                        (`cargo xtask deps`), the crates a browser page runs compiled for it
#                        (`cargo xtask browser-check`, no C compiler needed) and SRD Lite's
#                        record and Plan bindings (`cargo xtask srd-lite check`)
#   release-inputs       `cargo xtask check-release source`: versions, notices, the WebUI
#                        inventory, the bundle's resources (docs/rust-port/release-build.md)
#   tests-<crate>        `cargo test` of one workspace crate (a run without --share or --part
#                        tests the whole workspace at once instead)
#   srd-scenarios-<i>    the SRD Lite scenarios (crates/sylvia-owner/tests/srd_lite_scenarios.rs),
#                        scripted GM turns on the bundled package. Each takes up to a minute
#                        and they run one at a time, so `cargo test` skips them (#[ignore]);
#                        these parts run them, a third each (SYLVIA_SRD_SCENARIO_SHARD=i/3)
#   action-guarantee-<i> the action guarantee test (crates/sylvia-owner/tests/action_guarantee.rs):
#                        generated calls of every SRD Lite tool, checked against the promise of
#                        docs/design/engine-actions.md. `cargo test` skips the sweep (#[ignore]);
#                        these parts run it, a third of the tools each
#                        (SYLVIA_ACTION_GUARANTEE_SHARD=i/3)
#   try-everything-sample   the try-everything check (crates/sylvia-owner/tests/try_everything):
#                        every offered control of a seeded sample of each bundled ruleset's
#                        characters, in each situation the ruleset's roles allow, through the
#                        real owner; failures named and held by its ratchet (about ten minutes).
#                        The seed comes from the commit (printed; TRY_EVERYTHING_SEED overrides)
#   try-everything-complete the same check on everything: every character, situation, pair and
#                        seeded sequence (the only run that records the ratchet)
#   update-vectors       the desktop update's fault-plan vectors (target/faults)
#   desktop              the desktop host's tests (src-tauri, its own target folder), against
#                        the Rust owner and the scripted owner of src-tauri/examples
#   sessions             the Rust owner against every recorded comparison session
#   browser              the browser sessions (tests/*.cjs that drive the Rust host and owner)
#   frontend             Prettier's check of the page files, ESLint's recommended rules
#                        (tests/eslint.config.mjs), the strict type check of every page script
#                        (src-tauri/frontend/jsconfig.json), and the
#                        frontend tests (tests/frontend_*.cjs, node --test)
#   lab                  the Combat Lab (docs/architecture/combat-lab.md): the page built for the
#                        browser, whole fights played on it in a browser (tests/lab_play.cjs), and
#                        every reply and what the page draws compared with the desktop app's. The
#                        one part that needs a C compiler for the browser, which the build fetches
#                        (`cargo xtask lab`)
#
# Every part's failure fails the script, a session that differs from its recording included.
# A failing test file never stops the ones after it: every test run goes on to its end, and the
# files that failed are listed at the end of the script, with the part each belongs to.
# A part that fails keeps its work folder (logs, screenshots, databases) and prints where it is:
# delete it once you have read it. A part that passes leaves nothing behind.
# The last line is "PASS" or "FAIL: <parts>".
set -euo pipefail
cd "$(dirname "$0")/../.."

case "$(uname -s)" in
  Linux) platform=linux; exe="" ;;
  *) platform=windows; exe=".exe" ;;
esac
command -v cargo >/dev/null 2>&1 || . "$HOME/.cargo/env"

# Each part with a rough weight in minutes (a 4-vCPU Linux machine, warm cache), which --share
# uses to balance machines.
CRATES=(sylvia-base sylvia-domain sylvia-engine sylvia-store sylvia-app sylvia-commands
  sylvia-provider sylvia-agent sylvia-owner sylvia-lab sylvia-compare sylvia-update-signing xtask)
declare -A WEIGHT=(
  [lint]=14 [release-inputs]=3 [update-vectors]=6 [desktop]=12 [sessions]=25 [browser]=10 [frontend]=8 [lab]=15
  [tests-sylvia-base]=3 [tests-sylvia-domain]=6 [tests-sylvia-engine]=6 [tests-sylvia-store]=6
  [tests-sylvia-app]=20 [tests-sylvia-commands]=1 [tests-sylvia-provider]=10 [tests-sylvia-agent]=12 [tests-sylvia-owner]=14 [tests-sylvia-lab]=2
  [tests-sylvia-compare]=3 [tests-sylvia-update-signing]=1 [tests-xtask]=8
  [srd-scenarios-1]=8 [srd-scenarios-2]=8 [srd-scenarios-3]=8
  [action-guarantee-1]=5 [action-guarantee-2]=5 [action-guarantee-3]=5
  [try-everything-sample]=10 [try-everything-complete]=60
)
PARTS=(lint release-inputs)
for crate in "${CRATES[@]}"; do PARTS+=("tests-$crate"); done
PARTS+=(srd-scenarios-1 srd-scenarios-2 srd-scenarios-3 action-guarantee-1 action-guarantee-2 action-guarantee-3)
PARTS+=(try-everything-sample try-everything-complete)
PARTS+=(update-vectors desktop sessions browser frontend lab)

# Greedy balancing: the heaviest part first, each to the share with the least so far.
share_of() {
  local count=$1 name part best i
  local -a load
  local -A owner
  for ((i = 1; i <= count; i++)); do load[i]=0; done
  for part in $(for name in "${PARTS[@]}"; do printf '%s %s\n' "${WEIGHT[$name]}" "$name"; done |
    sort -k1,1nr -k2,2 | awk '{print $2}'); do
    best=1
    for ((i = 2; i <= count; i++)); do
      if [ "${load[i]}" -lt "${load[best]}" ]; then best=$i; fi
    done
    owner[$part]=$best
    load[best]=$((load[best] + WEIGHT[$part]))
  done
  for part in "${PARTS[@]}"; do printf '%s %s\n' "$part" "${owner[$part]}"; done
}

# Re-recording rewrites the vectors a check compares against, so a check run never does it.
if [ -n "${SYLVIA_RERECORD_VECTORS:-}" ]; then
  echo "SYLVIA_RERECORD_VECTORS is set: unset it. A check run never re-records its own expectations." >&2
  exit 2
fi

selected=()
whole=1
case "${1:-}" in
  --list)
    count="${2:-1}"
    share_of "$count" | while read -r part share; do
      printf '%-24s share %s of %s (about %s min)\n' "$part" "$share" "$count" "${WEIGHT[$part]}"
    done
    exit 0
    ;;
  --share)
    [[ "${2:-}" =~ ^([0-9]+)/([0-9]+)$ ]] && [ "${BASH_REMATCH[1]}" -ge 1 ] &&
      [ "${BASH_REMATCH[1]}" -le "${BASH_REMATCH[2]}" ] || { echo "--share needs I/N" >&2; exit 2; }
    index=${BASH_REMATCH[1]}
    count=${BASH_REMATCH[2]}
    while read -r part share; do
      [ "$share" = "$index" ] && selected+=("$part")
    done < <(share_of "$count")
    whole=0
    ;;
  --part)
    shift
    [ "$#" -gt 0 ] || { echo "--part needs part names (--list shows them)" >&2; exit 2; }
    for part in "$@"; do
      [ -n "${WEIGHT[$part]:-}" ] || { echo "unknown part $part (--list shows them)" >&2; exit 2; }
      selected+=("$part")
    done
    whole=0
    ;;
  "") selected=("${PARTS[@]}") ;;
  *) echo "usage: docs/rust-port/check.sh [--share I/N | --part NAME... | --list [N]]" >&2; exit 2 ;;
esac

failed_tests="$(mktemp)"
trap 'rm -f "$failed_tests"' EXIT
compare="target/debug/sylvia-compare$exe"
owner="target/debug/sylvia-gm-owner$exe"
# WebUI host sessions ("webui": true) run the host instead of the owner.
host="target/debug/sylvia-gm$exe"
failed=()

part_lint() {
  # One package at a time: `cargo fmt --all` passes every target to rustfmt on one command line,
  # which passed Windows' 32,767-character limit in deep worktrees (os error 206).
  for manifest in crates/*/Cargo.toml xtask/Cargo.toml src-tauri/Cargo.toml; do
    cargo fmt --manifest-path "$manifest" --check || return 1
  done
  cargo clippy --workspace --all-targets -- -D warnings || return 1
  # The owner's fault-plan build (the update vectors' build, in their target folder) has its own
  # code behind the feature.
  cargo clippy -p sylvia-owner --all-targets --features fault-plan,reference-version \
    --target-dir target/faults -- -D warnings || return 1
  # The desktop host is its own workspace; each platform lints its own cfg(target_os) code.
  host_placeholders
  cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets --locked -- -D warnings || return 1
  # No new import cycle of more than three files (xtask/cycles-allowlist.txt names the knots
  # still waiting to be broken).
  cargo xtask cycles || return 1
  # Nothing new loads a whole campaign or chat (xtask/whole-reads.txt names what still does).
  cargo xtask whole-reads || return 1
  # Counts that may only fall, and every harness limit registered (xtask/src/ratchet.rs).
  cargo xtask ratchet || return 1
  # The shipped owner carries no test-only features or crates (xtask/src/owner_features.rs).
  cargo xtask owner-features || return 1
  # Every dependency between workspace crates is in xtask/crate-deps.txt (xtask/src/deps.rs).
  cargo xtask deps || return 1
  # The crates a browser page runs still compile for it (xtask/src/browser_check.rs).
  cargo xtask browser-check || return 1
  # SRD Lite's record, contracts and refusal inputs match its sources, and every bundled Lite Plan
  # is bound to the bundled SRD Lite: a ready campaign starts on the snapshot its Plan retains, so
  # a Plan left behind would start new campaigns on older rules (xtask/src/srd_lite/mod.rs).
  cargo xtask srd-lite check || return 1
}

# What a release ships, checked from the source: versions, notices, the WebUI inventory, the
# bundle's resources (docs/rust-port/release-build.md). The release artifacts themselves are
# checked by the release build.
part_release_inputs() {
  cargo fetch --locked --quiet || return 1
  cargo fetch --locked --quiet --manifest-path src-tauri/Cargo.toml || return 1
  cargo xtask check-release source
}

# Every `cargo test` of a check run. A failing test file doesn't stop the ones after it, and the
# failed ones are noted for the list at the end. Cargo names them on stderr, after the last one:
#   error: 1 target failed:
#       `-p sylvia-owner --test runtime_warmup`
# A run that fails without that list didn't get as far as its tests.
cargo_test() {
  local log status names
  log="$(mktemp "$work/cargo-test.XXXXXX")"
  {
    cargo test --no-fail-fast "$@" 2>&1 >&3 3>&- | tee "$log" >&2 3>&-
    status=${PIPESTATUS[0]}
  } 3>&1
  if [ "$status" != 0 ]; then
    names="$(sed -n 's/^    `\(.*\)`\r\{0,1\}$/\1/p' "$log")"
    [ -n "$names" ] || names="did not build or start: cargo test $*"
    sed "s/^/$part: /" <<<"$names" >>"$failed_tests"
  fi
  return "$status"
}

part_tests() {
  cargo_test -p "$1"
}

part_srd_scenarios() {
  SYLVIA_SRD_SCENARIO_SHARD="$1/3" cargo_test -p sylvia-owner --test srd_lite_scenarios -- --ignored
}

part_action_guarantee() {
  SYLVIA_ACTION_GUARANTEE_SHARD="$1/3" cargo_test -p sylvia-owner --test action_guarantee -- --ignored
}

part_try_everything() {
  # The sample's seed comes from the commit under test, so the sample moves across characters
  # from one commit to the next; a sample fails only on a cause the ratchet doesn't know, so any
  # seed is safe. The complete run keeps the test's own seed: its sequences are recorded.
  local seed="${TRY_EVERYTHING_SEED:-}"
  if [ "$1" = sample ] && [ -z "$seed" ]; then
    local commit
    commit=$(git rev-parse --short=8 HEAD 2>/dev/null) && seed=$((16#$commit))
  fi
  if [ -n "$seed" ]; then
    echo "try-everything $1: seed $seed (TRY_EVERYTHING_SEED=$seed runs it again)"
    TRY_EVERYTHING_SEED="$seed" cargo_test -p sylvia-owner --test try_everything -- --ignored --exact "try_everything_$1" --nocapture
  else
    cargo_test -p sylvia-owner --test try_everything -- --ignored --exact "try_everything_$1" --nocapture
  fi
}

# The fault scenarios in the preparation and helper vectors run only in their own build, in
# target/faults, which also pins the update's running version to the reference's for the vectors
# recorded from it.
part_update_vectors() {
  cargo_test -p sylvia-owner --features fault-plan,reference-version --target-dir target/faults \
    --test preparation_vectors --test helper_vectors --test small_vectors \
    --test update_vectors --test controller_vectors --test diagnostics_vectors
}

# src-tauri is its own workspace with its own target folder. Its build script wants the bundled
# owner and its resources folder to exist, which only a release build stages, so a lint or test
# build gets empty placeholders (git-ignored; never shipped: the release build stages both
# afresh).
host_placeholders() {
  local triple
  triple="$(rustc -vV | sed -n 's/^host: //p')"
  if [ ! -e "src-tauri/binaries/sylvia-gm-owner-$triple$exe" ]; then
    mkdir -p src-tauri/binaries && : >"src-tauri/binaries/sylvia-gm-owner-$triple$exe"
  fi
  mkdir -p src-tauri/owner-resources
}

# The desktop host's tests. The integration tests and the development-owner test start the
# workspace's debug owner.
part_desktop() {
  cargo build -p sylvia-owner || return 1
  local root status=0
  root="$(pwd -W 2>/dev/null || pwd)"
  host_placeholders
  cargo_test --manifest-path src-tauri/Cargo.toml || status=1
  cargo_test --manifest-path src-tauri/Cargo.toml --lib a_development_build_starts_the_rust_owner -- --ignored || status=1
  SYLVIA_GM_TEST_OWNER_EXECUTABLE="$root/target/debug/sylvia-gm-owner$exe" \
    cargo_test --manifest-path src-tauri/Cargo.toml --test release_sidecar -- --ignored || status=1
  return "$status"
}

# The Rust owner against every session recorded for this platform (comparison-tool.md). Sessions
# that set SYLVIA_GM_FIXED_IDS (sessions whose dice follow action identities: combat, a skill check)
# or SYLVIA_GM_SESSION_UPDATES (the desktop update sessions, whose update checks must not reach
# GitHub) run the test owner, built with `fixed-ids` and `session-updates` in its own target
# folder.
part_sessions() {
  cargo build -p sylvia-owner -p sylvia-compare || return 1
  # The test owner: fixed provider-session identities (`fixed-ids`) and the in-memory release
  # service (`session-updates`), for the sessions that set SYLVIA_GM_FIXED_IDS or
  # SYLVIA_GM_SESSION_UPDATES. An update check never reaches GitHub in a session.
  cargo build -p sylvia-owner --features fixed-ids,session-updates --bins --target-dir target/fixed-ids || return 1
  local fixed_owner="target/fixed-ids/debug/sylvia-gm-owner$exe"
  local recordings="crates/sylvia-compare/recordings/$platform"
  # Sessions that wait on real timers for minutes run only with SYLVIA_CHECK_SLOW=1.
  local slow_sessions=" webui-remote-capacity "
  local same=0 skipped=0 status=0 session name program reference result
  local -a different=()
  for session in crates/sylvia-compare/sessions/*.session.json; do
    name="$(basename "$session" .session.json)"
    if [ "${SYLVIA_CHECK_SLOW:-}" != 1 ] && [[ "$slow_sessions" == *" $name "* ]]; then
      echo "$name: slow, skipped (SYLVIA_CHECK_SLOW=1 runs it)"
      skipped=$((skipped + 1))
      continue
    fi
    reference="$recordings/$name.recording.json"
    if [ ! -f "$reference" ]; then
      echo "$name: no $platform recording"
      different+=("$name")
      continue
    fi
    program="$owner"
    if grep -q '"webui": true' "$session"; then program="$host"; fi
    if grep -q '"SYLVIA_GM_FIXED_IDS"\|"SYLVIA_GM_SESSION_UPDATES"' "$session"; then program="$fixed_owner"; fi
    result=0
    "$compare" check --session "$session" --reference "$reference" --owner "$program" \
      --work "$work/rust-$name" --limit 20 || result=$?
    if [ "$result" = 0 ]; then
      same=$((same + 1))
      rm -rf "$work/rust-$name" || true
    else
      different+=("$name")
    fi
  done
  echo "sessions: $same same, ${#different[@]} different or not run, $skipped slow ones skipped"
  if [ "${#different[@]}" -ne 0 ]; then
    echo "sessions that differ or could not run: ${different[*]}"
    status=1
    # What changed, across every session that ran to a recording.
    local -a candidates=()
    for result in "$work"/rust-*/candidate.recording.json; do
      if [ -f "$result" ]; then candidates+=("$result"); fi
    done
    if [ "${#candidates[@]}" -ne 0 ]; then
      "$compare" groups --session crates/sylvia-compare/sessions --reference "$recordings" "${candidates[@]}" ||
        echo "the changes could not be grouped"
    fi
  fi
  return "$status"
}

need_playwright() {
  if [ ! -d tests/node_modules/playwright ]; then
    echo "no tests/node_modules/playwright: run npm ci in tests/ (scripts/setup_linux_dev.sh does)"
    return 1
  fi
}

# Browser sessions (tests/*.cjs that drive an owner) against the Rust host and owner. Only the
# sessions in `hooked` use a browser-test hook; they run a host built with browser-hooks in its
# own target folder, so every other session runs the ordinary build.
part_browser() {
  need_playwright || return 1
  cargo build -p sylvia-owner -p sylvia-compare || return 1
  cargo build -p sylvia-owner --features browser-hooks --bins --target-dir target/browser || return 1
  local hooked="webui-expiry-recovery" status=0 session name program
  for session in crates/sylvia-compare/browser/*.session.json; do
    name="$(basename "$session" .session.json)"
    program="$host"
    case " $hooked " in *" $name "*) program="target/browser/debug/sylvia-gm$exe" ;; esac
    if "$compare" browse --session "$session" --owner "$program" --work "$work/browse-$name"; then
      rm -rf "$work/browse-$name" || true
    else
      status=1
    fi
  done
  return "$status"
}

# The frontend: the page files must match Prettier (.prettierrc.json), the page scripts must pass
# ESLint's recommended rules and are type-checked from their JSDoc under TypeScript's strict mode
# (any error fails), then the tests run the shipped frontend in Node and in a headless browser, no
# owner. Three tests need a running host and are skipped here; the browser sessions above run them.
part_frontend() {
  need_playwright || return 1
  if [ ! -f tests/node_modules/typescript/bin/tsc ]; then
    echo "no tests/node_modules/typescript: run npm ci in tests/"
    return 1
  fi
  node tests/node_modules/prettier/bin/prettier.cjs --check --log-level warn "src-tauri/frontend/*.{js,css,html}" "lab/page/*.{js,css}" || return 1
  node tests/node_modules/eslint/bin/eslint.js -c tests/eslint.config.mjs "src-tauri/frontend/*.js" "lab/page/*.js" || return 1
  node tests/node_modules/typescript/bin/tsc -p src-tauri/frontend/jsconfig.json || return 1
  node tests/node_modules/typescript/bin/tsc -p lab/page/jsconfig.json || return 1
  node --test --test-concurrency=2 tests/frontend_*.cjs
}

# The Combat Lab: build its page, play whole fights on it in a browser, then give every call the page
# made to the desktop app and compare the replies.
part_lab() {
  need_playwright || return 1
  local target="${CARGO_TARGET_DIR:-$PWD/target}"
  local page="$target/lab-page" plays="$target/lab-plays"
  rm -rf "$page" "$plays"
  cargo xtask lab --output "$page" || return 1
  node tests/lab_play.cjs "$page" "$plays" || return 1
  cargo build -p sylvia-owner || return 1
  cargo_test -p sylvia-lab --test sameness --no-run || return 1
  # Three comparisons that share nothing but the fights, and what the page says to a visitor the
  # fight can't be played for, at the same time.
  local status=0 test job jobs=()
  node tests/lab_page.cjs "$page" "$plays" "$target/debug/sylvia-gm$exe" & jobs+=($!)
  node tests/lab_visit.cjs "$page" & jobs+=($!)
  for test in the_page_answers the_desktop_app; do
    LAB_PAGE="$page" LAB_PLAYS="$plays" cargo_test -p sylvia-lab --test sameness -- --ignored "$test" & jobs+=($!)
  done
  for job in "${jobs[@]}"; do wait "$job" || status=1; done
  [ "$status" -eq 0 ] || return 1
  rm -rf "$page" "$plays"
}

run_part() {
  local part=$1 started=$SECONDS status=0 work
  work="$(mktemp -d)"
  echo
  echo "== $part"
  case "$part" in
    lint) part_lint || status=$? ;;
    release-inputs) part_release_inputs || status=$? ;;
    tests) cargo_test --workspace || status=$? ;;
    tests-*) part_tests "${part#tests-}" || status=$? ;;
    srd-scenarios-*) part_srd_scenarios "${part#srd-scenarios-}" || status=$? ;;
    action-guarantee-*) part_action_guarantee "${part#action-guarantee-}" || status=$? ;;
    try-everything-*) part_try_everything "${part#try-everything-}" || status=$? ;;
    update-vectors) part_update_vectors || status=$? ;;
    desktop) part_desktop || status=$? ;;
    sessions) part_sessions || status=$? ;;
    browser) part_browser || status=$? ;;
    frontend) part_frontend || status=$? ;;
    lab) part_lab || status=$? ;;
  esac
  if [ "$status" = 0 ]; then
    rm -rf "${work:?}" || true
  else
    failed+=("$part")
    # Nothing in it, nothing to keep.
    rmdir "$work" 2>/dev/null || echo "$part: its work folder is kept in $work"
  fi
  echo "== $part: $([ "$status" = 0 ] && echo passed || echo FAILED) in $((SECONDS - started)) s"
}

if [ "$whole" = 1 ]; then
  for part in lint release-inputs tests srd-scenarios-1 srd-scenarios-2 srd-scenarios-3 action-guarantee-1 action-guarantee-2 \
    action-guarantee-3 try-everything-sample try-everything-complete update-vectors desktop sessions browser \
    frontend lab; do
    run_part "$part"
  done
else
  echo "parts: ${selected[*]}"
  for part in "${selected[@]}"; do run_part "$part"; done
fi

echo
if [ -s "$failed_tests" ]; then
  echo "test files that failed:"
  sed 's/^/  /' "$failed_tests"
fi
if [ "${#failed[@]}" -eq 0 ]; then
  echo "PASS"
else
  echo "FAIL: ${failed[*]}"
  exit 1
fi
