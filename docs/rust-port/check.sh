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
#   SYLVIA_CHECK_SLOW=1 docs/rust-port/check.sh  also the sessions that wait minutes on real
#                                            timers (webui-remote-capacity)
#
# The parts:
#   lint                 rustfmt and clippy on every crate, the import-cycle guard (`cargo xtask
#                        cycles`) and the shipped owner's feature gates
#   release-inputs       `cargo xtask check-release source`: versions, notices, the WebUI
#                        inventory, the bundle's resources (docs/rust-port/release-build.md)
#   tests-<crate>        `cargo test` of one workspace crate (a run without --share or --part
#                        tests the whole workspace at once instead)
#   srd-scenarios-<i>    the SRD Lite scenarios (crates/sylvia-owner/tests/srd_lite_scenarios.rs),
#                        scripted GM turns on the bundled package. Each takes up to a minute
#                        and they run one at a time, so `cargo test` skips them (#[ignore]);
#                        these parts run them, a third each (SYLVIA_SRD_SCENARIO_SHARD=i/3)
#   update-vectors       the desktop update's fault-plan vectors (target/faults)
#   desktop              the desktop host's tests (src-tauri, its own target folder), against
#                        the Rust owner and the scripted owner of src-tauri/examples
#   sessions             the Rust owner against every recorded comparison session
#   browser              the browser sessions (tests/*.cjs that drive the Rust host and owner)
#   frontend             the type check of the page scripts marked // @ts-check (tsc --checkJs,
#                        src-tauri/frontend/jsconfig.json) and the frontend tests
#                        (tests/frontend_*.cjs, node --test)
#
# Every part's failure fails the script, a session that differs from its recording included.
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
CRATES=(sylvia-base sylvia-domain sylvia-engine sylvia-store sylvia-app sylvia-provider
  sylvia-agent sylvia-owner sylvia-compare sylvia-update-signing xtask)
declare -A WEIGHT=(
  [lint]=8 [release-inputs]=3 [update-vectors]=6 [desktop]=12 [sessions]=25 [browser]=10 [frontend]=8
  [tests-sylvia-base]=3 [tests-sylvia-domain]=6 [tests-sylvia-engine]=6 [tests-sylvia-store]=6
  [tests-sylvia-app]=20 [tests-sylvia-provider]=10 [tests-sylvia-agent]=12 [tests-sylvia-owner]=14
  [tests-sylvia-compare]=3 [tests-sylvia-update-signing]=1 [tests-xtask]=8
  [srd-scenarios-1]=8 [srd-scenarios-2]=8 [srd-scenarios-3]=8
)
PARTS=(lint release-inputs)
for crate in "${CRATES[@]}"; do PARTS+=("tests-$crate"); done
PARTS+=(srd-scenarios-1 srd-scenarios-2 srd-scenarios-3 update-vectors desktop sessions browser frontend)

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

work="$(mktemp -d)"
trap 'rm -rf "${work:?}"' EXIT
compare="target/debug/sylvia-compare$exe"
owner="target/debug/sylvia-gm-owner$exe"
# WebUI host sessions ("webui": true) run the host instead of the owner.
host="target/debug/sylvia-gm$exe"
failed=()

part_lint() {
  # One package at a time: `cargo fmt --all` passes every target to rustfmt on one command line,
  # which passed Windows' 32,767-character limit in deep worktrees (os error 206).
  for manifest in crates/*/Cargo.toml xtask/Cargo.toml; do
    cargo fmt --manifest-path "$manifest" --check || return 1
  done
  cargo clippy --workspace --all-targets -- -D warnings || return 1
  # No new import cycle of more than three files (xtask/cycles-allowlist.txt names the knots
  # still waiting to be broken).
  cargo xtask cycles || return 1
  # Vector hooks (sylvia-engine's `vector-hooks`) are test tooling: the shipped owner must not
  # contain them, so its dependency graph without dev-dependencies must not enable the feature.
  if cargo tree -p sylvia-owner -e features,no-dev -i sylvia-engine | grep -q 'vector-hooks'; then
    echo "sylvia-owner enables sylvia-engine's vector-hooks feature"
    return 1
  fi
  # A download client pinned to one PEM file (sylvia-provider's `test-trust`) is test tooling too.
  if cargo tree -p sylvia-owner -e features,no-dev -i sylvia-provider | grep -q 'test-trust'; then
    echo "sylvia-owner enables sylvia-provider's test-trust feature"
    return 1
  fi
  # Test-only features of the owner: the WebUI host's browser-test hooks (`browser-hooks`), the
  # desktop update's fault plan (`fault-plan`), the fixed provider-session identities
  # (`fixed-ids`), the update's running version pinned to the reference's (`reference-version`)
  # and the sessions' in-memory release service (`session-updates`). The shipped owner must
  # enable none of them. `-i sylvia-owner` makes
  # cargo tree print the root crate's own features, which a plain `-p` tree leaves out.
  # Update signing (#615) is maintainer tooling: the shipped owner verifies signatures but never
  # contains the signing crate, nor ed25519-dalek's key-file (pkcs8) support.
  local owner_graph
  owner_graph="$(cargo tree -p sylvia-owner -e normal,build --prefix none)" || return 1
  if grep -q '^sylvia-update-signing ' <<<"$owner_graph"; then
    echo "the shipped sylvia-owner depends on sylvia-update-signing"
    return 1
  fi
  if cargo tree -p sylvia-owner -e features,no-dev -i ed25519-dalek | grep -q 'feature "pkcs8"'; then
    echo "the shipped sylvia-owner enables ed25519-dalek's pkcs8 feature"
    return 1
  fi
  local owner_features
  owner_features="$(cargo tree -p sylvia-owner -i sylvia-owner -e features,no-dev)" || return 1
  for feature in browser-hooks fault-plan fixed-ids reference-version session-updates; do
    if grep -q "feature \"$feature\"" <<<"$owner_features"; then
      echo "the shipped sylvia-owner enables its $feature feature"
      return 1
    fi
  done
}

# What a release ships, checked from the source: versions, notices, the WebUI inventory, the
# bundle's resources (docs/rust-port/release-build.md). The release artifacts themselves are
# checked by the release build.
part_release_inputs() {
  cargo fetch --locked --quiet || return 1
  cargo fetch --locked --quiet --manifest-path src-tauri/Cargo.toml || return 1
  cargo xtask check-release source
}

part_tests() {
  cargo test -p "$1"
}

part_srd_scenarios() {
  SYLVIA_SRD_SCENARIO_SHARD="$1/3" cargo test -p sylvia-owner --test srd_lite_scenarios -- --ignored
}

# The fault scenarios in the preparation and helper vectors run only in their own build, in
# target/faults, which also pins the update's running version to the reference's for the vectors
# recorded from it.
part_update_vectors() {
  cargo test -p sylvia-owner --features fault-plan,reference-version --target-dir target/faults \
    --test preparation_vectors --test helper_vectors --test small_vectors \
    --test update_vectors --test controller_vectors --test diagnostics_vectors
}

# The desktop host's tests. src-tauri is its own workspace with its own target folder; its build
# script wants the bundled owner and its resources folder to exist, which only a release build
# stages, so a test build gets empty placeholders (git-ignored; never shipped: the release build
# stages both afresh). The integration tests and the development-owner test start the
# workspace's debug owner.
part_desktop() {
  cargo build -p sylvia-owner || return 1
  local triple root
  triple="$(rustc -vV | sed -n 's/^host: //p')"
  root="$(pwd -W 2>/dev/null || pwd)"
  if [ ! -e "src-tauri/binaries/sylvia-gm-owner-$triple$exe" ]; then
    mkdir -p src-tauri/binaries && : >"src-tauri/binaries/sylvia-gm-owner-$triple$exe"
  fi
  mkdir -p src-tauri/owner-resources
  cargo test --manifest-path src-tauri/Cargo.toml || return 1
  cargo test --manifest-path src-tauri/Cargo.toml --lib a_development_build_starts_the_rust_owner     -- --ignored || return 1
  SYLVIA_GM_TEST_OWNER_EXECUTABLE="$root/target/debug/sylvia-gm-owner$exe"     cargo test --manifest-path src-tauri/Cargo.toml --test release_sidecar -- --ignored
}

# The Rust owner against every session recorded for this platform (comparison-tool.md). Sessions
# that set SYLVIA_GM_FIXED_IDS (the combat sessions, whose initiative follows action identities)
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
    if [ "$result" = 0 ]; then same=$((same + 1)); else different+=("$name"); fi
  done
  echo "sessions: $same same, ${#different[@]} different or not run, $skipped slow ones skipped"
  if [ "${#different[@]}" -ne 0 ]; then
    echo "sessions that differ or could not run: ${different[*]}"
    status=1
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
    "$compare" browse --session "$session" --owner "$program" --work "$work/browse-$name" || status=1
  done
  return "$status"
}

# The frontend: the page scripts that opt in with // @ts-check are type-checked from their JSDoc
# (any error fails), then the tests run the shipped frontend in Node and in a headless browser, no
# owner. Three tests need a running host and are skipped here; the browser sessions above run them.
part_frontend() {
  need_playwright || return 1
  if [ ! -f tests/node_modules/typescript/bin/tsc ]; then
    echo "no tests/node_modules/typescript: run npm ci in tests/"
    return 1
  fi
  node tests/node_modules/typescript/bin/tsc -p src-tauri/frontend/jsconfig.json || return 1
  node --test --test-concurrency=2 tests/frontend_*.cjs
}

run_part() {
  local part=$1 started=$SECONDS status=0
  echo
  echo "== $part"
  case "$part" in
    lint) part_lint || status=$? ;;
    release-inputs) part_release_inputs || status=$? ;;
    tests-*) part_tests "${part#tests-}" || status=$? ;;
    srd-scenarios-*) part_srd_scenarios "${part#srd-scenarios-}" || status=$? ;;
    update-vectors) part_update_vectors || status=$? ;;
    desktop) part_desktop || status=$? ;;
    sessions) part_sessions || status=$? ;;
    browser) part_browser || status=$? ;;
    frontend) part_frontend || status=$? ;;
  esac
  echo "== $part: $([ "$status" = 0 ] && echo passed || echo FAILED) in $((SECONDS - started)) s"
  [ "$status" = 0 ] || failed+=("$part")
}

if [ "$whole" = 1 ]; then
  run_part lint
  run_part release-inputs
  echo
  echo "== tests (the whole workspace)"
  started=$SECONDS
  if cargo test --workspace; then
    echo "== tests: passed in $((SECONDS - started)) s"
  else
    echo "== tests: FAILED in $((SECONDS - started)) s"
    failed+=(tests)
  fi
  for part in srd-scenarios-1 srd-scenarios-2 srd-scenarios-3 update-vectors desktop sessions browser frontend; do
    run_part "$part"
  done
else
  echo "parts: ${selected[*]}"
  for part in "${selected[@]}"; do run_part "$part"; done
fi

echo
if [ "${#failed[@]}" -eq 0 ]; then
  echo "PASS"
else
  echo "FAIL: ${failed[*]}"
  exit 1
fi
