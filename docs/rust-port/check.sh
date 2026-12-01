#!/usr/bin/env bash
# The Rust port's check command. Run from anywhere inside the checkout, on Linux or in Git Bash.
#
#   docs/rust-port/check.sh                  format, lint, tests, then the Rust owner against
#                                            every recorded session for this platform
#   docs/rust-port/check.sh --record-python  also (re)record every session from the Python
#                                            owner first; needs the snapshot's .venv
#   SYLVIA_CHECK_SLOW=1 docs/rust-port/check.sh  also run the sessions that wait minutes on
#                                            real timers (webui-remote-capacity)
#
# Format, lint and test failures fail the script. Session differences do not: they are the
# port's remaining work, printed one line per session. Report those lines in the pull request.
set -euo pipefail
cd "$(dirname "$0")/../.."

case "$(uname -s)" in
  Linux) platform=linux; exe=""; python="$PWD/.venv/bin/python" ;;
  *) platform=windows; exe=".exe"; python="$(pwd -W 2>/dev/null || pwd)/.venv/Scripts/python.exe" ;;
esac
# The checkout as the Python interpreter names it (a Windows path in Git Bash).
root="$(pwd -W 2>/dev/null || pwd)"
command -v cargo >/dev/null 2>&1 || . "$HOME/.cargo/env"

echo "== format"
# One package at a time: `cargo fmt --all` passes every target to rustfmt on one command line,
# which passed Windows' 32,767-character limit in deep worktrees (os error 206).
for manifest in crates/*/Cargo.toml; do
  cargo fmt --manifest-path "$manifest" --check
done
echo "== lint"
cargo clippy --workspace --all-targets -- -D warnings
echo "== tests"
cargo test --workspace
echo "== build"
cargo build -p sylvia-owner -p sylvia-compare
# Vector hooks (sylvia-engine's `vector-hooks`) are test tooling: the shipped owner must not
# contain them, so its dependency graph without dev-dependencies must not enable the feature.
if cargo tree -p sylvia-owner -e features,no-dev -i sylvia-engine | grep -q 'vector-hooks'; then
  echo "sylvia-owner enables sylvia-engine's vector-hooks feature"; exit 1
fi
# Test-only features of the owner: the WebUI host's browser-test hooks (`browser-hooks`), the
# desktop update's fault plan (`fault-plan`), the fixed provider-session identities (`fixed-ids`)
# and the update's running version pinned to the Python reference's (`reference-version`). The
# shipped owner must enable none of them. `-i sylvia-owner` makes cargo tree print the root
# crate's own features, which a plain `-p` tree leaves out.
owner_features="$(cargo tree -p sylvia-owner -i sylvia-owner -e features,no-dev)"
for feature in browser-hooks fault-plan fixed-ids reference-version; do
  if grep -q "feature \"$feature\"" <<<"$owner_features"; then
    echo "the shipped sylvia-owner enables its $feature feature"; exit 1
  fi
done
# The fault scenarios in the preparation and helper vectors run only in their own build, in
# target/faults, which also pins the update's running version to the reference's for the vectors
# recorded from it.
echo "== desktop-update vectors (sylvia-owner fault-plan and reference-version, target/faults)"
cargo test -p sylvia-owner --features fault-plan,reference-version --target-dir target/faults \
  --test preparation_vectors --test helper_vectors --test small_vectors \
  --test update_vectors --test controller_vectors --test diagnostics_vectors

# What a release ships, checked from the source: versions, notices, the WebUI inventory, the
# bundle's resources (docs/rust-port/release-build.md). Needs Python 3.11 or newer; the release
# artifacts themselves are checked by the release build.
echo "== release inputs"
release_python=""
for candidate in python3 python; do
  if command -v "$candidate" >/dev/null 2>&1 && "$candidate" -c 'import sys; sys.exit(sys.version_info < (3, 11))' 2>/dev/null; then
    release_python="$candidate"; break
  fi
done
if [ -z "$release_python" ]; then
  echo "skipped: no Python 3.11 or newer"
else
  cargo fetch --locked --quiet
  cargo fetch --locked --quiet --manifest-path src-tauri/Cargo.toml
  "$release_python" -I scripts/release/test_release_tools.py
  "$release_python" -I scripts/release/check_release.py source
fi

compare="target/debug/sylvia-compare$exe"
owner="target/debug/sylvia-gm-owner$exe"
# WebUI host sessions ("webui": true) run the host instead of the owner.
host="target/debug/sylvia-gm$exe"
sessions=crates/sylvia-compare/sessions
recordings="crates/sylvia-compare/recordings/$platform"
work="$(mktemp -d)"
trap 'rm -rf "${work:?}"' EXIT
python_owner=(--owner "$python" --arg -B --arg -m --arg sylvia_gm.interfaces.owner_process)
python_host=(--owner "$python" --arg -B --arg -m --arg sylvia_gm.main)
is_webui() { grep -q '"webui": true' "$1"; }
# Sessions that set SYLVIA_GM_FIXED_IDS (the combat sessions, whose initiative follows action
# identities) run Python's owner through the fixed-identity wrapper, and a Rust owner built with
# `fixed-ids` in its own target folder, so every other session runs the ordinary build.
python_fixed=(--owner "$python" --arg -B --arg "$root/crates/sylvia-compare/fixtures/fixed-ids/owner.py")
fixed_owner="target/fixed-ids/debug/sylvia-gm-owner$exe"
uses_fixed_ids() { grep -q '"SYLVIA_GM_FIXED_IDS"' "$1"; }

if [ "${1:-}" = "--record-python" ]; then
  echo "== record from the Python owner ($platform)"
  [ -x "$python" ] || { echo "no Python reference environment at $python"; exit 2; }
  mkdir -p "$recordings"
  for session in "$sessions"/*.session.json; do
    name="$(basename "$session" .session.json)"
    if is_webui "$session"; then python_command=("${python_host[@]}"); else python_command=("${python_owner[@]}"); fi
    if uses_fixed_ids "$session"; then python_command=("${python_fixed[@]}"); fi
    "$compare" record --session "$session" --out "$work/record-$name" "${python_command[@]}"
    # A reference is only kept if Python reproduces it: anything that varies between two
    # Python runs must be declared in the session's rules first.
    "$compare" check --session "$session" --reference "$work/record-$name/$name.recording.json" \
      --work "$work/again-$name" --owner-version 0.4.1 "${python_command[@]}"
    cp "$work/record-$name/$name.recording.json" "$recordings/"
  done
fi

echo "== Rust owner against the Python recordings ($platform)"
# Sessions that wait on real timers for minutes run only with SYLVIA_CHECK_SLOW=1.
slow_sessions=" webui-remote-capacity "
cargo build -p sylvia-owner --features fixed-ids --bins --target-dir target/fixed-ids
for session in "$sessions"/*.session.json; do
  name="$(basename "$session" .session.json)"
  if [ "${SYLVIA_CHECK_SLOW:-}" != 1 ] && [[ "$slow_sessions" == *" $name "* ]]; then
    echo "$name: slow, skipped (SYLVIA_CHECK_SLOW=1 runs it)"
    continue
  fi
  reference="$recordings/$name.recording.json"
  if [ ! -f "$reference" ]; then
    echo "$name: no $platform recording yet"
    continue
  fi
  program="$owner"; if is_webui "$session"; then program="$host"; fi
  if uses_fixed_ids "$session"; then program="$fixed_owner"; fi
  "$compare" check --session "$session" --reference "$reference" --owner "$program" \
    --work "$work/rust-$name" --limit 0 || true
done

# Browser tests (tests/*.cjs that drive an owner) against the Rust host and owner. They need
# the locked Playwright in tests/node_modules (`npm ci` there; scripts/setup_linux_dev.sh
# installs it with its browser). A failure fails the script.
echo "== browser tests against the Rust host ($platform)"
if [ ! -d tests/node_modules/playwright ]; then
  echo "skipped: no tests/node_modules (run npm ci in tests/)"
else
  # Only these sessions use a browser-test hook; they run a host built with browser-hooks
  # in its own target folder, so every other session runs the ordinary build.
  hooked="webui-expiry-recovery"
  cargo build -p sylvia-owner --features browser-hooks --bins --target-dir target/browser
  browser_failed=0
  for session in crates/sylvia-compare/browser/*.session.json; do
    name="$(basename "$session" .session.json)"
    program="$host"
    case " $hooked " in *" $name "*) program="target/browser/debug/sylvia-gm$exe" ;; esac
    "$compare" browse --session "$session" --owner "$program" --work "$work/browse-$name" || browser_failed=1
  done
  [ "$browser_failed" = 0 ] || { echo "browser tests failed"; exit 1; }
fi
