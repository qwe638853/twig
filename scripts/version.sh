#!/usr/bin/env bash
# Prints the package version from Cargo.toml.
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
sed -n 's/^version = "\(.*\)"$/\1/p' "$repo/Cargo.toml" | head -n 1
