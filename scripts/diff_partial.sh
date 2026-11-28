#!/usr/bin/env bash
# Differential test for partial formatting (--lines, --offset/--length): picks random ranges in
# each .java file under a directory and compares javafmt's stdout and stderr with
# google-java-format's. Run inside `nix develop`.
#
# Usage: scripts/diff_partial.sh <source-dir> [max-files] [seed]
set -uo pipefail
SRC=$1
MAX=${2:-100}
RANDOM=${3:-1}
BIN=${BIN:-$(pwd)/target/release/javafmt}
n=0
bad=0
while IFS= read -r f; do
  lines=$(wc -l < "$f")
  bytes=$(wc -c < "$f")
  a=$(( RANDOM % (lines > 1 ? lines : 1) + 1 ))
  b=$(( a + RANDOM % 6 ))
  o=$(( RANDOM % (bytes > 0 ? bytes : 1) ))
  for args in "--lines=$a:$b" "--offset=$o --length=$(( RANDOM % 40 ))"; do
    n=$((n + 1))
    # shellcheck disable=SC2086
    ref=$(google-java-format $args "$f" 2>&1)
    # shellcheck disable=SC2086
    ours=$("$BIN" $args "$f" 2>&1)
    if [ "$ref" != "$ours" ]; then
      bad=$((bad + 1))
      echo "DIFF $f $args"
    fi
  done
done < <(find "$SRC" -name '*.java' -type f | LC_ALL=C sort | head -n "$MAX")
echo "partial formatting: $n cases, $((n - bad)) identical, $bad differ"
