#!/bin/bash
# Runs the same checks as CI on this machine, for every toolchain that is installed.
# Usage (from anywhere): bash tools/run_local_tests.sh
# Exit code: 0 when every step that ran passed, 1 when a step failed (skipped steps do not fail the run)
# Logs: test-logs/<time>/ (summary.txt and one log per step)
cd "$(dirname "$0")/.."
REPO=$(pwd)
OUT="$REPO/test-logs/$(date +%Y%m%d-%H%M%S)"
CASES=/tmp/wirepack_cases
mkdir -p "$OUT"
SUM="$OUT/summary.txt"
: > "$SUM"
{ echo "host: $(uname -a)"; for t in cargo rustc node npm python3 java gradle swift dart; do printf '%s: ' $t; (command -v $t >/dev/null && ($t --version 2>&1 | head -1)) || echo "not installed"; done; } > "$OUT/env.txt" 2>&1

step() { # step <name> <dir> <command>
  local name=$1 dir=$2; shift 2
  printf '%-28s ' "$name" | tee -a "$SUM"
  local t0=$(date +%s)
  if (cd "$REPO/$dir" && eval "$@") > "$OUT/$name.log" 2>&1; then r=OK; else r=FAIL; fi
  echo "$r ($(( $(date +%s) - t0 ))s)" | tee -a "$SUM"
}
skip() { printf '%-28s SKIP (%s)\n' "$1" "$2" | tee -a "$SUM"; }
have() { command -v "$1" >/dev/null 2>&1; }
# macOS has a /usr/bin/java stub even without a JDK, so check that java actually runs
have_java() { java -version >/dev/null 2>&1; }

if have cargo; then
  step rust-fmt wirepack "cargo fmt --check"
  step rust-clippy wirepack "cargo clippy --all-targets -- -D warnings"
  step rust-test wirepack "cargo test --release"
  step rust-test-nodefault wirepack "cargo test --release --no-default-features --lib"
  step rust-doc wirepack "RUSTDOCFLAGS='-D warnings' cargo doc --no-deps"
  step rust-build-release wirepack "cargo build --release"
else skip rust "cargo not installed"; fi

CLI_OK=0; [ -x "$REPO/wirepack/target/release/wirepack" ] && have python3 && CLI_OK=1
if [ $CLI_OK = 1 ]; then
  step prepare-interop . "rm -rf $CASES && python3 tools/prepare_interop_tests.py $CASES"
else skip prepare-interop "needs the Rust release build and python3"; fi

if have node && have npm; then
  if have cargo && rustup target list --installed 2>/dev/null | grep -q wasm32-unknown-unknown; then
    step wasm-build wirepack-wasm "./build.sh"
  else skip wasm-build "wasm32-unknown-unknown target not installed (JS tests use the existing pkg)"; fi
  step js-install wirepack-js "npm ci"
  step js-test wirepack-js "npm run build && npm test"
else skip js "node/npm not installed"; fi

if have_java && have gradle && [ $CLI_OK = 1 ]; then
  GL="$(dirname "$(dirname "$(readlink -f "$(which gradle)")")")/lib"
  [ -d "$GL" ] || GL="$(dirname "$(dirname "$(readlink -f "$(which gradle)")")")/libexec/lib"
  step kotlin-test wirepack-kotlin "GRADLE_LIB='$GL' sh ./build-local.sh src/test/kotlin $CASES/kotlin && java -Xss8m -cp \"build/main:build/test:\$(ls '$GL'/kotlin-stdlib-2*.jar | grep -v -- -jdk | head -1)\" InteropTestKt $CASES"
else skip kotlin-test "needs a JDK, gradle and the interop cases"; fi

if have swift; then
  if [ $CLI_OK = 1 ]; then step swift-test . "WIREPACK_CASES=$CASES swift test"
  else step swift-test . "swift test"; fi
else skip swift-test "swift not installed"; fi

if have dart; then
  if [ $CLI_OK = 1 ]; then step dart-test wirepack-dart "dart pub get && WIREPACK_CASES=$CASES dart test"
  else step dart-test wirepack-dart "dart pub get && dart test"; fi
else skip dart-test "dart not installed"; fi

echo "logs: $OUT"
# Exit with 1 when a step failed, so callers (scripts, CI, the .command wrapper) see the failure
if grep -q FAIL "$SUM"; then
  echo "RESULT: FAIL" | tee -a "$SUM"
  exit 1
fi
echo "RESULT: OK" | tee -a "$SUM"
exit 0
