# video-hasher

Compute [vPDQ](https://github.com/facebook/ThreatExchange/tree/main/vpdq) perceptual hashes of videos, as a Rust library and a command-line tool.

vPDQ samples frames from a video and computes a [PDQ](https://github.com/facebook/ThreatExchange/tree/main/pdq) hash for each one. Two videos are similar when most of their frame hashes are within a small Hamming distance of each other, which survives re-encoding, resizing and similar edits. Frame hashing uses the [`pdqhash`](https://github.com/darwinium-com/pdqhash) crate by Darwinium.

## Requirements

Video decoding uses the `ffmpeg` and `ffprobe` command-line tools, so [FFmpeg](https://ffmpeg.org/download.html) must be installed and on your `PATH` (or passed with `--ffmpeg` / `--ffprobe`). This keeps the binary small, free of native build dependencies, and able to read every format FFmpeg supports.

## CLI

Prebuilt binaries for Linux (x86_64, aarch64), Windows (x86_64) and macOS (universal binary for Apple Silicon and Intel, cross-compiled with [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild)) are on the [Releases page](../../releases).

Every push to `main` publishes a new versioned release. The version is the `major.minor` from `Cargo.toml` with the next free patch number (`v0.1.0`, `v0.1.1`, ...); bump `major` or `minor` in `Cargo.toml` to start a new series, or push a `v*` tag to release an exact version.

Each archive has a `.sha256` checksum next to it. On macOS, binaries downloaded with a browser are quarantined; run `xattr -d com.apple.quarantine video-hasher` once before using it.

### Docker

Each release also publishes a multi-arch image (`linux/amd64`, `linux/arm64`) with FFmpeg included, tagged with the version (`0.1.3`), the series (`0.1`) and `latest`:

```sh
# Hash ./clip.mp4 and write ./clip.mp4.vpdq
docker run --rm -v "$PWD:/data" ghcr.io/tree4free/video-hasher clip.mp4

# Print the hashes to stdout
docker run --rm -v "$PWD:/data" ghcr.io/tree4free/video-hasher clip.mp4 -o -
```

The working directory in the container is `/data`, and it runs as user `1000`; if your files belong to another user, add `--user "$(id -u):$(id -g)"` so the hash file can be written. `ffmpeg` and `ffprobe` are available too, e.g. with `--entrypoint ffprobe`. To build the image yourself (compiles from source):

```sh
docker build -t video-hasher .
```

### Homebrew (macOS and Linux)

```sh
brew install tree4free/tools/video-hasher
```

The formula installs the prebuilt binary for macOS (universal) or Linux (x86_64, aarch64) and pulls in FFmpeg. Each release attaches it as `video-hasher.rb` and pushes it to the [tap](https://github.com/Tree4Free/homebrew-tools). Pushing to the tap needs a `HOMEBREW_TAP_TOKEN` secret in this repository: a fine-grained token with **Contents: read and write** on `Tree4Free/homebrew-tools`. Without it the release still succeeds and only the tap update is skipped. To render the formula by hand:

```sh
packaging/homebrew/render-formula.sh v0.1.0 > Formula/video-hasher.rb
```

To build from source:

```sh
cargo install --git https://github.com/Tree4Free/video-hasher
```

Usage:

```sh
# Writes clip.mp4.vpdq, choosing the sampling rate from the video's duration
video-hasher clip.mp4

# Hash 2 frames per second and write to a specific file
video-hasher clip.mp4 --sample-rate 2 -o clip.vpdq

# One frame every 5 seconds, printed to stdout
video-hasher clip.mp4 --interval 5 -o -
```

| Option | Description |
|---|---|
| `-o, --output <PATH>` | Output file (default: `<video>.vpdq`, `-` for stdout) |
| `-r, --sample-rate <FPS>` | Frames per second to hash: `2`, `0.5`, `1/5`, or `auto` (default) |
| `-i, --interval <SECONDS>` | Hash one frame every N seconds (alternative to `--sample-rate`) |
| `--frame-size <N>` | Scale frames to NxN before hashing (default 512, `0` = native resolution) |
| `--ffmpeg <PATH>`, `--ffprobe <PATH>` | Paths to the FFmpeg tools |
| `-f, --force` | Overwrite an existing output file |
| `-q, --quiet` | No progress or summary output |

### Automatic sampling rate

| Video duration | Sampling rate |
|---|---|
| up to 1 minute | 2 fps |
| up to 10 minutes | 1 fps |
| up to 30 minutes | 0.5 fps (every 2 s) |
| up to 2 hours | 0.25 fps (every 4 s) |
| longer | about 1800 frames in total, at least one every 30 s |

The rate never exceeds the video's own frame rate.

### Hash file format

The output uses the same text format as Meta's ThreatExchange vPDQ tools, one line per sampled frame:

```text
frame_number,quality,pdq_hash_hex,timestamp_seconds
0,100,65de02bdb017fc0bcea0b7d093ea0af4e45f960bfa05f904a6c8dbb4b930a44b,0.000
30,100,23fbd80477f8884ff620bddee2059dc0c677f880cf62d8b5a440d934ec66a5d8,1.000
```

`quality` ranges from 0 to 100; frames below 50 (e.g. solid colours) are ignored when matching.

## Library

```toml
[dependencies]
# default-features = false skips the CLI dependencies (clap)
video-hasher = { git = "https://github.com/Tree4Free/video-hasher", default-features = false }
```

```rust
use video_hasher::{MatchOptions, SamplingRate, VideoHash, VideoHasher};

// Automatic sampling rate
let a = video_hasher::hash_video("original.mp4")?;
a.save("original.vpdq")?;

// Explicit sampling rate and progress callback
let b = VideoHasher::new()
    .sampling_rate(SamplingRate::Fps(1.0))
    .hash_with("reupload.mp4", |p| eprintln!("{} frames", p.frames_hashed))?;

// Compare two videos with the vPDQ matching algorithm
let other = VideoHash::load("other.vpdq")?;
let result = a.compare(&other, &MatchOptions::default());
if result.is_match(80.0) {
    println!("match: {:.1}% / {:.1}%", result.query_match_percent, result.compared_match_percent);
}
```

The crate also exposes `hash_image` / `hash_rgb` for hashing individual frames from your own decoder, and `PdqHash` with hex parsing and Hamming distance.

## Development

```sh
cargo test     # end-to-end tests run when ffmpeg is installed, and are skipped otherwise
cargo clippy --all-targets
```

## License

MIT
