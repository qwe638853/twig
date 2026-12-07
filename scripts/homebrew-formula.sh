#!/usr/bin/env bash
# Prints the Homebrew formula for a release:
#
#   scripts/homebrew-formula.sh VERSION SHA256SUMS [BASE_URL]
#
# SHA256SUMS is the release's checksum file (`<sha256>  twig-VERSION-TARGET.tar.gz` per line).
# BASE_URL defaults to the GitHub release download URL for vVERSION.
set -euo pipefail
[ $# -ge 2 ] || { echo "usage: scripts/homebrew-formula.sh VERSION SHA256SUMS [BASE_URL]" >&2; exit 2; }
version=$1 sums=$2
base=${3:-https://github.com/qwe638853/twig/releases/download/v$version}

sha() {
  local file="twig-$version-$1.tar.gz" hash
  hash=$(awk -v f="$file" '$2 == f || $2 == "*" f { print $1 }' "$sums")
  [ -n "$hash" ] || { echo "homebrew-formula.sh: no checksum for $file in $sums" >&2; exit 1; }
  echo "$hash"
}
mac_arm=$(sha aarch64-apple-darwin)
mac_intel=$(sha x86_64-apple-darwin)
linux_arm=$(sha aarch64-unknown-linux-musl)
linux_intel=$(sha x86_64-unknown-linux-musl)

cat <<RUBY
class Twig < Formula
  desc "Project tree and read-only file viewer for the Rex terminal"
  homepage "https://github.com/qwe638853/twig"
  version "$version"
  license "MIT"

  on_macos do
    on_arm do
      url "$base/twig-$version-aarch64-apple-darwin.tar.gz"
      sha256 "$mac_arm"
    end
    on_intel do
      url "$base/twig-$version-x86_64-apple-darwin.tar.gz"
      sha256 "$mac_intel"
    end
  end

  on_linux do
    on_arm do
      url "$base/twig-$version-aarch64-unknown-linux-musl.tar.gz"
      sha256 "$linux_arm"
    end
    on_intel do
      url "$base/twig-$version-x86_64-unknown-linux-musl.tar.gz"
      sha256 "$linux_intel"
    end
  end

  def install
    bin.install "twig"
  end

  def caveats
    <<~EOS
      To add twig to Rex (Cmd+Shift+E opens the tree), run:
        twig setup-rex
    EOS
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/twig --version")
  end
end
RUBY
