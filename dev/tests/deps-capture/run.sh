#!/bin/sh
# Temporary (prompt 22): run.sh OUT_DIR [FIXTURES_DIR]; run from the workspace root.
set -e
out=$(realpath -m "$1"); fix=$(realpath -m "${2:-$1-fixtures}")
[ -d "$fix" ] || python3 dev/tests/deps-capture/gen_fixtures.py "$fix"
DEPS_FIXTURES=$fix DEPS_CAPTURE=$out cargo test --release -q -p fretscribe-audio deps_capture >/dev/null
cargo run --release -q -p fretscribe-demos --example deps_capture_lut -- "$out"
echo "captured $(ls "$out" | wc -l) files in $out"
