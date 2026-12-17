#!/usr/bin/env bash
# Prints a Homebrew formula for a published video-hasher release, filling in
# the version and the sha256 of each prebuilt archive from the release's
# .sha256 assets.
#
#   packaging/homebrew/render-formula.sh v0.1.0 > video-hasher.rb
#
# Needs the GitHub CLI (`gh`), authenticated or with GH_TOKEN set.
set -euo pipefail

tag="${1:?usage: $0 <tag, e.g. v0.1.0>}"
repo="${GITHUB_REPOSITORY:-Tree4Free/video-hasher}"
version="${tag#v}"

if [[ "$tag" != v* ]]; then
  echo "error: '$tag' is not a versioned release tag (v*)." >&2
  echo "Homebrew formulae need fixed checksums, so the rolling 'dev' release can't be used." >&2
  exit 1
fi

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
# Plain REST calls, so this also works for private repositories.
gh api "repos/$repo/releases/tags/$tag" \
  --jq '.assets[] | select(.name | endswith(".tar.gz.sha256")) | "\(.id) \(.name)"' |
  while read -r id name; do
    gh api -H "Accept: application/octet-stream" "repos/$repo/releases/assets/$id" > "$tmp/$name"
  done

sha() {
  local file="$tmp/video-hasher-$1.tar.gz.sha256"
  [[ -f "$file" ]] || { echo "error: release $tag has no asset for $1" >&2; exit 1; }
  local sum
  sum="$(awk '{print $1; exit}' "$file")"
  [[ "$sum" =~ ^[0-9a-f]{64}$ ]] || { echo "error: bad checksum in $file" >&2; exit 1; }
  echo "$sum"
}

mac="$(sha universal-apple-darwin)"
linux_x86="$(sha x86_64-unknown-linux-musl)"
linux_arm="$(sha aarch64-unknown-linux-musl)"
base="https://github.com/$repo/releases/download/$tag"

cat <<RUBY
class VideoHasher < Formula
  desc "Compute vPDQ perceptual hashes of videos"
  homepage "https://github.com/$repo"
  version "$version"
  license "MIT"

  on_macos do
    # One universal binary for Apple Silicon and Intel.
    url "$base/video-hasher-universal-apple-darwin.tar.gz"
    sha256 "$mac"
  end

  on_linux do
    on_intel do
      url "$base/video-hasher-x86_64-unknown-linux-musl.tar.gz"
      sha256 "$linux_x86"
    end
    on_arm do
      url "$base/video-hasher-aarch64-unknown-linux-musl.tar.gz"
      sha256 "$linux_arm"
    end
  end

  # Video decoding shells out to ffmpeg and ffprobe.
  depends_on "ffmpeg"

  def install
    bin.install "video-hasher"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/video-hasher --version")

    system Formula["ffmpeg"].opt_bin/"ffmpeg", "-loglevel", "error", "-f", "lavfi",
           "-i", "testsrc=duration=2:size=128x128:rate=10", "clip.mp4"
    system bin/"video-hasher", "clip.mp4", "-o", "clip.vpdq"
    assert_path_exists testpath/"clip.vpdq"
  end
end
RUBY
