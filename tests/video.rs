//! End-to-end tests that need `ffmpeg` and `ffprobe` on PATH. They are
//! skipped (with a message) when FFmpeg is not installed.

use std::path::{Path, PathBuf};
use std::process::Command;

use video_hasher::{MatchOptions, SamplingRate, VideoHash, VideoHasher};

fn ffmpeg_available() -> bool {
    let ok = |p: &str| {
        Command::new(p)
            .arg("-version")
            .output()
            .is_ok_and(|o| o.status.success())
    };
    let available = ok("ffmpeg") && ok("ffprobe");
    if !available {
        eprintln!("skipping: ffmpeg/ffprobe not found on PATH");
    }
    available
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("video-hasher-test-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Renders a synthetic test video with ffmpeg's `testsrc2` source.
fn make_video(path: &Path, seconds: u32, size: &str, extra: &[&str]) {
    let status = Command::new("ffmpeg")
        .args(["-nostdin", "-y", "-loglevel", "error", "-f", "lavfi", "-i"])
        .arg(format!("testsrc2=size={size}:rate=25:duration={seconds}"))
        .args(extra)
        .args(["-pix_fmt", "yuv420p"])
        .arg(path)
        .status()
        .expect("run ffmpeg");
    assert!(status.success(), "ffmpeg failed to create test video");
}

#[test]
fn hashes_video_with_auto_rate() {
    if !ffmpeg_available() {
        return;
    }
    let dir = temp_dir("auto");
    let video = dir.join("clip.mp4");
    make_video(&video, 10, "320x240", &[]);

    let hasher = VideoHasher::new();
    let info = hasher.probe(&video).unwrap();
    assert!((info.duration.unwrap() - 10.0).abs() < 0.2);
    assert_eq!(info.frame_rate, Some(25.0));

    // 10 s clip -> auto rate is 2 fps -> 20 frames.
    let hash = hasher.hash(&video).unwrap();
    assert_eq!(hash.len(), 20);
    assert_eq!(hash.frames[0].timestamp, 0.0);
    assert_eq!(hash.frames[1].timestamp, 0.5);
    assert_eq!(hash.frames[1].frame_number, 13); // round(0.5 * 25)
    assert!(hash.frames.iter().all(|f| f.quality > 50));

    // Hashing is deterministic.
    assert_eq!(hasher.hash(&video).unwrap(), hash);

    // Round-trips through a hash file.
    let file = dir.join("clip.vpdq");
    hash.save(&file).unwrap();
    assert_eq!(VideoHash::load(&file).unwrap(), hash);

    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn explicit_rate_and_matching() {
    if !ffmpeg_available() {
        return;
    }
    let dir = temp_dir("match");
    let original = dir.join("original.mp4");
    let reencoded = dir.join("reencoded.mkv");
    make_video(&original, 8, "640x360", &[]);
    // Same content, downscaled and re-encoded at a much lower quality.
    let status = Command::new("ffmpeg")
        .args(["-nostdin", "-y", "-loglevel", "error", "-i"])
        .arg(&original)
        .args(["-vf", "scale=320:180", "-c:v", "libx264", "-crf", "40"])
        .arg(&reencoded)
        .status()
        .unwrap();
    assert!(status.success());

    let hasher = VideoHasher::new().sampling_rate(SamplingRate::Fps(1.0));
    let a = hasher.hash(&original).unwrap();
    let b = hasher.hash(&reencoded).unwrap();
    assert_eq!(a.len(), 8);
    assert_eq!(b.len(), 8);

    let r = a.compare(&b, &MatchOptions::default());
    assert!(r.is_match(80.0), "expected a match, got {r:?}");

    // A different video should not match.
    let other = dir.join("other.mp4");
    let status = Command::new("ffmpeg")
        .args(["-nostdin", "-y", "-loglevel", "error", "-f", "lavfi", "-i"])
        .arg("mandelbrot=size=320x240:rate=25")
        .args(["-t", "8", "-pix_fmt", "yuv420p"])
        .arg(&other)
        .status()
        .unwrap();
    assert!(status.success());
    let c = hasher.hash(&other).unwrap();
    let r = a.compare(&c, &MatchOptions::default());
    assert!(!r.is_match(50.0), "unexpected match: {r:?}");

    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn cli_writes_hash_file() {
    if !ffmpeg_available() {
        return;
    }
    let dir = temp_dir("cli");
    let video = dir.join("clip.mp4");
    make_video(&video, 4, "320x240", &[]);
    let bin = env!("CARGO_BIN_EXE_video-hasher");

    // Default output path and auto rate (4 s -> 2 fps -> 8 frames).
    let out = Command::new(bin).arg(&video).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let default_out = dir.join("clip.mp4.vpdq");
    assert_eq!(VideoHash::load(&default_out).unwrap().len(), 8);

    // Refuses to overwrite without --force.
    let out = Command::new(bin).arg(&video).output().unwrap();
    assert!(!out.status.success());

    // Explicit interval and output path.
    let custom = dir.join("custom.txt");
    let out = Command::new(bin)
        .arg(&video)
        .args(["--interval", "2", "-o"])
        .arg(&custom)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(VideoHash::load(&custom).unwrap().len(), 2);

    // Stdout output with a sample rate.
    let out = Command::new(bin)
        .arg(&video)
        .args(["--sample-rate", "1", "-o", "-", "--quiet"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let parsed = VideoHash::read_from(&out.stdout[..]).unwrap();
    assert_eq!(parsed.len(), 4);
    assert!(out.stderr.is_empty());

    // Missing input fails cleanly.
    let out = Command::new(bin)
        .arg(dir.join("nope.mp4"))
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not found"));

    std::fs::remove_dir_all(dir).ok();
}
