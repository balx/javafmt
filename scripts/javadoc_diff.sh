#!/usr/bin/env bash
# Differential test of src/javadoc.rs against the reference google-java-format JavadocFormatter.
# Run inside `nix develop`.
#
#   scripts/javadoc_diff.sh                  regenerate tests/javadoc_cases.txt (gjf's own javadoc
#                                            test cases + 1500 fuzz cases) and run the test
#   scripts/javadoc_diff.sh <count> [seed]   run <count> fuzz cases from a scratch fixture
set -euo pipefail
cd "$(dirname "$0")/.."
gjf_src="${GJF_SRC:-$HOME/.cache/javafmt/gjf}"
jar="$(sed -n 's/.* -jar \([^ ]*\.jar\).*/\1/p' "$(command -v google-java-format)")"
if [[ $# -eq 0 ]]; then
  java -cp "$jar" scripts/JavadocOracle.java "$gjf_src" tests/javadoc_cases.txt
  cargo test --test javadoc -- --nocapture
else
  cases="$(mktemp)"
  trap 'rm -f "$cases"' EXIT
  java -cp "$jar" scripts/JavadocOracle.java "$gjf_src" "$cases" "$1" "${2:-$RANDOM}"
  JAVADOC_CASES="$cases" cargo test --test javadoc matches_reference_formatter -- --nocapture
fi
