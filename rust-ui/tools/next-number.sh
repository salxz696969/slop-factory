#!/usr/bin/env bash
# The number of the next release, from the newest tag `rust-v<number>`. The tag of a release that was taken back stays, so
# that its number never comes again.
set -euo pipefail
own=$(sed -n 's/.*const RELEASE: &str = "\(.*\)";.*/\1/p' "$(dirname "$0")/../build.rs")
last=$(git ls-remote --tags "https://github.com/$GITHUB_REPOSITORY" \
  | sed -nE 's|.*refs/tags/rust-v([0-9]+(\.[0-9]+)?)$|\1|p' | sort -V | tail -n 1)
test -n "$own" && test -n "$last"
part=0
if [[ "$last" == *.* ]]; then part=${last#*.}; fi
printf '%s\n' "$own" "${last%%.*}.$((part + 1))" | sort -V | tail -n 1
