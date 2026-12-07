#!/usr/bin/env bash
# Runs every check CI would: formatting, clippy, tests and the resource benchmark.
#
#   scripts/check.sh              on this machine
#   scripts/check.sh --linux      inside the OrbStack machine `twig-test` (Ubuntu 24.04),
#                                 created and provisioned on first use
#   scripts/check.sh --remove-vm  deletes `twig-test`
#
# Stops at the first failure and exits non-zero. Only `twig-test` is ever created or
# deleted; other OrbStack machines are left alone.
set -euo pipefail

VM=twig-test
repo=$(cd "$(dirname "$0")/.." && pwd)

step() { printf '\n\033[1m==> %s\033[0m\n' "$*"; }

local_checks() {
  cd "$repo"
  local target=${CARGO_TARGET_DIR:-$repo/target}
  step "cargo fmt --check"
  cargo fmt --check
  step "cargo clippy"
  cargo clippy --all-targets --locked -- -D warnings
  step "cargo test"
  cargo test --locked
  step "cargo build --release"
  cargo build --release --locked
  step "resource benchmark"
  python3 bench/bench.py "$target/release/twig"
  step "all checks passed on $(uname -sm)"
}

need_orb() {
  command -v orbctl >/dev/null || { echo "check.sh: --linux needs OrbStack (orbctl)" >&2; exit 1; }
}

vm_exists() { orbctl list -q 2>/dev/null | grep -qx "$VM"; }

provision() {
  if ! vm_exists; then
    step "creating OrbStack machine $VM (ubuntu:noble)"
    orbctl create ubuntu:noble "$VM"
  fi
  orbctl start "$VM" >/dev/null 2>&1 || true
  if ! orb -m "$VM" bash -lc 'command -v cargo >/dev/null'; then
    step "provisioning $VM (packages and Rust toolchain, once)"
    orb -m "$VM" -u root bash -c \
      'apt-get update -q && DEBIAN_FRONTEND=noninteractive apt-get install -yq build-essential curl git python3 procps'
    orb -m "$VM" bash -c \
      'curl -fsSL https://sh.rustup.rs | sh -s -- -y -q --profile minimal -c clippy -c rustfmt'
  fi
}

linux_checks() {
  need_orb
  provision
  step "running checks in $VM"
  # The Mac's home is mounted at the same path inside the machine. Build output goes to the
  # machine's own home so the Mac's target/ is never touched.
  orb -m "$VM" bash -lc "cd '$repo' && CARGO_TARGET_DIR=\$HOME/.cache/twig-target scripts/check.sh"
}

case "${1:-}" in
  "") local_checks ;;
  --linux) linux_checks ;;
  --remove-vm)
    need_orb
    if vm_exists; then orbctl delete -f "$VM"; echo "deleted $VM"; else echo "$VM doesn't exist"; fi
    ;;
  -h | --help) sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//' ;;
  *) echo "usage: scripts/check.sh [--linux | --remove-vm]" >&2; exit 2 ;;
esac
