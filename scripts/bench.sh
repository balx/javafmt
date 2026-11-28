#!/usr/bin/env bash
# Benchmarks javafmt against google-java-format with hyperfine, plus peak memory.
# Both tools run in --dry-run mode (read, format, compare; nothing written) on guava, which is
# already gjf-formatted, so the work is the same as a pre-commit check of clean files.
# Run inside `nix develop`. Usage: scripts/bench.sh <guava-checkout>
set -euo pipefail
GUAVA=$(cd "$1" && pwd)
BIN=${BIN:-$(pwd)/target/release/javafmt}
OUT=${OUT:-bench}
mkdir -p "$OUT"

one="$GUAVA/guava/src/com/google/common/collect/ImmutableList.java"
find "$GUAVA/guava/src/com/google/common/collect" -name '*.java' | LC_ALL=C sort > "$OUT/collect.txt"
find "$GUAVA" -name '*.java' | LC_ALL=C sort > "$OUT/all.txt"
echo "single file: $(wc -l < "$one") lines; collect: $(wc -l < "$OUT/collect.txt") files; all: $(wc -l < "$OUT/all.txt") files"

hyperfine -N --warmup 3 --runs 20 --export-markdown "$OUT/single.md" \
  -n google-java-format "google-java-format -n $one" \
  -n javafmt "$BIN -n $one"
hyperfine -N --warmup 1 --runs 10 --export-markdown "$OUT/collect.md" \
  -n google-java-format "google-java-format -n @$OUT/collect.txt" \
  -n javafmt "$BIN -n @$OUT/collect.txt"
hyperfine -N --warmup 1 --runs 5 --export-markdown "$OUT/all.md" \
  -n google-java-format "google-java-format -n @$OUT/all.txt" \
  -n javafmt "$BIN -n @$OUT/all.txt"

# Peak resident memory (macOS /usr/bin/time -l reports bytes; GNU time -v reports KiB).
rss() {
  if /usr/bin/time -l true 2>&1 | grep -q "maximum resident"; then
    /usr/bin/time -l "$@" 2>&1 >/dev/null | awk '/maximum resident set size/ { printf "%.0f MiB\n", $1 / 1048576 }'
  else
    /usr/bin/time -v "$@" 2>&1 >/dev/null | awk -F: '/Maximum resident/ { printf "%.0f MiB\n", $2 / 1024 }'
  fi
}
for target in "$one" "@$OUT/collect.txt" "@$OUT/all.txt"; do
  echo "peak RSS for ${target##*/}: google-java-format $(rss google-java-format -n "$target"), javafmt $(rss "$BIN" -n "$target")"
done
