#!/usr/bin/env bash
# Runs google-java-format's own formatter testdata through javafmt, in the same mode as
# FormatterIntegrationTest (cleanup off, imports untouched), and reports the pass rate.
# Usage: scripts/testdata.sh [gjf-source-dir]   (default: ~/.cache/javafmt/gjf)
set -u
GJF=${1:-$HOME/.cache/javafmt/gjf}
BIN=${BIN:-target/release/javafmt}
DIR=$GJF/core/src/test/resources/com/google/googlejavaformat/java/testdata
OUT=${OUT:-/tmp/javafmt-testdata}
mkdir -p "$OUT"
pass=0; fail=0; failed=()
for f in "$DIR"/*.input; do
  name=$(basename "$f" .input)
  if "$BIN" --cleanup=false --skip-sorting-imports --skip-removing-unused-imports - < "$f" > "$OUT/$name.actual" 2> "$OUT/$name.err" \
     && cmp -s "$OUT/$name.actual" "$DIR/$name.output"; then
    pass=$((pass+1))
  else
    fail=$((fail+1)); failed+=("$name")
  fi
done
echo "testdata: $pass passed, $fail failed, of $((pass+fail))"
printf "%s\n" "${failed[@]+"${failed[@]}"}" > "$OUT/failed.txt"
