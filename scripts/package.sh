#!/usr/bin/env bash
# Packs a built twig binary for release:
#
#   scripts/package.sh TARGET BINARY [OUTDIR]
#
# writes OUTDIR/twig-VERSION-TARGET.tar.gz (OUTDIR defaults to dist/), holding a folder of
# the same name with twig, README.md and LICENSE. VERSION comes from Cargo.toml.
set -euo pipefail
[ $# -ge 2 ] || { echo "usage: scripts/package.sh TARGET BINARY [OUTDIR]" >&2; exit 2; }
target=$1 binary=$2 out=${3:-dist}
repo=$(cd "$(dirname "$0")/.." && pwd)
version=$("$repo/scripts/version.sh")
name="twig-$version-$target"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/$name" "$out"
install -m 755 "$binary" "$stage/$name/twig"
cp "$repo/README.md" "$repo/LICENSE" "$stage/$name/"
# Files owned by root in the archive, whoever built it (GNU tar, else bsdtar on macOS).
tar -C "$stage" -czf "$out/$name.tar.gz" --owner=0 --group=0 "$name" 2>/dev/null \
  || tar -C "$stage" -czf "$out/$name.tar.gz" --uid 0 --gid 0 "$name"
echo "$out/$name.tar.gz"
