#!/bin/sh
# Installs twig, a project tree and read-only viewer for the Rex terminal.
#
#   curl -fsSL https://raw.githubusercontent.com/qwe638853/twig/main/install.sh | sh
#
# Downloads the prebuilt binary for this machine from twig's GitHub Releases, checks it
# against the release's SHA256SUMS, and puts it in ~/.local/bin. No sudo.
#
#   TWIG_VERSION=0.1.0       a specific release instead of the latest
#   TWIG_INSTALL_DIR=DIR     install there instead of ~/.local/bin
#
# For testing against a local copy of a release:
#   TWIG_RELEASES_URL=URL    where releases live (default: twig's GitHub Releases); the
#                            archives are read from URL/download/vVERSION/
#   TWIG_LATEST_URL=URL      JSON naming the latest release's tag (default: GitHub's API)
set -eu

repo=qwe638853/twig
releases=${TWIG_RELEASES_URL:-https://github.com/$repo/releases}
latest_api=${TWIG_LATEST_URL:-https://api.github.com/repos/$repo/releases/latest}
dir=${TWIG_INSTALL_DIR:-$HOME/.local/bin}

say() { printf 'twig: %s\n' "$*"; }
fail() { printf 'twig: %s\n' "$*" >&2; exit 1; }

# Fetches URL to FILE (or stdout with -), with curl or wget.
fetch() {
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --proto '=https,http' -o "$2" "$1"
  elif command -v wget >/dev/null 2>&1; then
    wget -q -O "$2" "$1"
  else
    fail "needs curl or wget"
  fi
}

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d ' ' -f 1
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | cut -d ' ' -f 1
  else
    fail "needs sha256sum or shasum to check the download"
  fi
}

case "$(uname -s)" in
  Darwin) os=apple-darwin ;;
  Linux) os=unknown-linux-musl ;;
  *) fail "no prebuilt twig for $(uname -s); build it with: cargo install --git https://github.com/$repo" ;;
esac
case "$(uname -m)" in
  arm64 | aarch64) arch=aarch64 ;;
  x86_64 | amd64) arch=x86_64 ;;
  *) fail "no prebuilt twig for $(uname -m); build it with: cargo install --git https://github.com/$repo" ;;
esac
target=$arch-$os

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM

if [ -n "${TWIG_VERSION:-}" ]; then
  version=${TWIG_VERSION#v}
else
  fetch "$latest_api" "$tmp/latest.json" || fail "couldn't find the latest release at $latest_api"
  version=$(sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"v\{0,1\}\([^"]*\)".*/\1/p' "$tmp/latest.json" | head -n 1)
  [ -n "$version" ] || fail "couldn't read the latest version from $latest_api"
fi

name=twig-$version-$target
base=$releases/download/v$version
say "downloading twig $version for $target"
fetch "$base/$name.tar.gz" "$tmp/$name.tar.gz" || fail "couldn't download $base/$name.tar.gz"
fetch "$base/SHA256SUMS" "$tmp/SHA256SUMS" || fail "couldn't download $base/SHA256SUMS"

want=$(awk -v f="$name.tar.gz" '$2 == f || $2 == "*" f { print $1 }' "$tmp/SHA256SUMS")
[ -n "$want" ] || fail "SHA256SUMS has no entry for $name.tar.gz"
got=$(sha256 "$tmp/$name.tar.gz")
[ "$got" = "$want" ] || fail "checksum mismatch for $name.tar.gz (expected $want, got $got); not installing"

tar -xzf "$tmp/$name.tar.gz" -C "$tmp"
[ -f "$tmp/$name/twig" ] || fail "the archive has no $name/twig"
mkdir -p "$dir"
# Into place in one step, so a running twig is never left with a half-written file.
cp "$tmp/$name/twig" "$dir/.twig.new"
chmod 755 "$dir/.twig.new"
mv -f "$dir/.twig.new" "$dir/twig"
say "installed $("$dir/twig" --version) to $dir/twig"

case ":$PATH:" in
  *":$dir:"*) ;;
  *) say "$dir isn't on your PATH; add it, e.g. in ~/.zshrc: export PATH=\"$dir:\$PATH\"" ;;
esac
say "next, add twig to Rex: twig setup-rex"
