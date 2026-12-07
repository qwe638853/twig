#!/usr/bin/env bash
# Prints the CHANGELOG.md section for VERSION (the lines under "## VERSION" or "## [VERSION]",
# up to the next "## "), and fails if there is none, so a release never goes out without notes.
set -euo pipefail
[ $# -eq 1 ] || { echo "usage: scripts/release-notes.sh VERSION" >&2; exit 2; }
repo=$(cd "$(dirname "$0")/.." && pwd)
[ -f "$repo/CHANGELOG.md" ] || { echo "release-notes.sh: there is no CHANGELOG.md" >&2; exit 1; }
notes=$(awk -v v="$1" '
  /^## / { if (found) exit; h=$2; gsub(/[][]/, "", h); if (h == v) { found=1; next } }
  found { print }
' "$repo/CHANGELOG.md" | sed -e '/./,$!d')
[ -n "$notes" ] || { echo "release-notes.sh: CHANGELOG.md has no section for $1" >&2; exit 1; }
printf '%s\n' "$notes"
