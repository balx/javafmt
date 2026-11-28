#!/usr/bin/env bash
# Differential test: formats every .java file under a directory with google-java-format and with
# javafmt, and reports how many outputs are byte-identical. Also checks that javafmt's output is
# idempotent. Run inside `nix develop` (needs the reference google-java-format on PATH).
#
# Usage: scripts/diff_corpus.sh <source-dir> <work-dir> [extra formatter flags...]
set -euo pipefail
SRC=$(cd "$1" && pwd)
WORK=$2
shift 2
FLAGS=("$@")
BIN=${BIN:-$(pwd)/target/release/javafmt}

rm -rf "$WORK"
mkdir -p "$WORK/ref" "$WORK/ours"
(cd "$SRC" && find . -name '*.java' -type f | LC_ALL=C sort) > "$WORK/files.txt"
rsync -a --files-from="$WORK/files.txt" "$SRC/" "$WORK/ref/"
rsync -a --files-from="$WORK/files.txt" "$SRC/" "$WORK/ours/"
total=$(wc -l < "$WORK/files.txt" | tr -d ' ')

# Both tools take many files per invocation; batch to stay under ARG_MAX.
(cd "$WORK/ref" && tr '\n' '\0' < ../files.txt | xargs -0 -n 2000 google-java-format "${FLAGS[@]+"${FLAGS[@]}"}" -i 2> ../ref.err || true)
(cd "$WORK/ours" && tr '\n' '\0' < ../files.txt | xargs -0 -n 2000 "$BIN" "${FLAGS[@]+"${FLAGS[@]}"}" -i 2> ../ours.err || true)

# Files each tool rejected (diagnostics look like "./path/File.java:12:3: error: ...").
grep -o '^\./[^:]*\.java' "$WORK/ref.err" | LC_ALL=C sort -u > "$WORK/ref_errors.txt" || true
grep -o '^\./[^:]*\.java' "$WORK/ours.err" | LC_ALL=C sort -u > "$WORK/ours_errors.txt" || true

same=0
: > "$WORK/mismatches.txt"
while IFS= read -r f; do
  if cmp -s "$WORK/ref/$f" "$WORK/ours/$f"; then
    same=$((same + 1))
  else
    echo "$f" >> "$WORK/mismatches.txt"
  fi
done < "$WORK/files.txt"

# Idempotence: formatting our output again must not change it.
(cd "$WORK/ours" && tr '\n' '\0' < ../files.txt | xargs -0 -n 2000 "$BIN" "${FLAGS[@]+"${FLAGS[@]}"}" -n 2> /dev/null > ../not_idempotent.txt || true)

# gjf itself is not idempotent on some inputs; only count files where we differ from gjf.
(cd "$WORK/ref" && tr '\n' '\0' < ../files.txt | xargs -0 -n 2000 google-java-format "${FLAGS[@]+"${FLAGS[@]}"}" -n 2> /dev/null > ../ref_not_idempotent.txt || true)
LC_ALL=C sort -o "$WORK/not_idempotent.txt" "$WORK/not_idempotent.txt"
LC_ALL=C sort -o "$WORK/ref_not_idempotent.txt" "$WORK/ref_not_idempotent.txt"
LC_ALL=C comm -3 "$WORK/not_idempotent.txt" "$WORK/ref_not_idempotent.txt" > "$WORK/idempotence_diffs.txt"
ref_nonidem=$(wc -l < "$WORK/ref_not_idempotent.txt" | tr -d ' ')
idem_diff=$(wc -l < "$WORK/idempotence_diffs.txt" | tr -d ' ')

ref_err=$(wc -l < "$WORK/ref_errors.txt" | tr -d ' ')
ours_err=$(wc -l < "$WORK/ours_errors.txt" | tr -d ' ')
mism=$(wc -l < "$WORK/mismatches.txt" | tr -d ' ')
nonidem=$(wc -l < "$WORK/not_idempotent.txt" | tr -d ' ')
pct=$(awk -v s="$same" -v t="$total" 'BEGIN { printf "%.2f", (t ? 100 * s / t : 0) }')
echo "files: $total  identical: $same ($pct%)  mismatched: $mism  gjf errors: $ref_err  javafmt errors: $ours_err  non-idempotent: $nonidem (gjf: $ref_nonidem, differing: $idem_diff)"
