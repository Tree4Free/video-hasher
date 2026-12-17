use std::ffi::OsString;
use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::JoinHandle;

use crate::error::{Error, Result};
use crate::pdq::hash_rgb;
use crate::sampling::SamplingRate;
use crate::vpdq::{FrameHash, VideoHash};

/// Default edge length (in pixels) frames are scaled to before hashing.
///
/// PDQ reduces every image to 64x64 internally, so hashing a 512x512
/// downscale gives practically identical hashes while being much faster than
/// decoding and hashing full-resolution frames.
pub const DEFAULT_FRAME_SIZE: u32 = 512;

/// Information about a video, as reported by `ffprobe`.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoInfo {
    /// Duration in seconds, if known.
    pub duration: Option<f64>,
    /// Average frame rate of the first video stream, if known.
    pub frame_rate: Option<f64>,
}

/// Progress information passed to the callback of [`VideoHasher::hash_with`].
#[derive(Debug, Clone, Copy)]
pub struct Progress<'a> {
    /// What `ffprobe` reported about the video.
    pub info: &'a VideoInfo,
    /// The sampling rate in use, in frames per second.
    pub sample_rate: f64,
    /// Number of frames hashed so far, including `frame`.
    pub frames_hashed: usize,
    /// The frame that was just hashed.
    pub frame: &'a FrameHash,
}

/// Computes vPDQ hashes of video files.
///
/// Decoding is delegated to the `ffmpeg` and `ffprobe` command-line tools,
/// which must be installed (on `PATH`, or configured with
/// [`VideoHasher::ffmpeg_path`] / [`VideoHasher::ffprobe_path`]). This keeps
/// the crate free of native build dependencies and supports every format
/// FFmpeg can read.
///
/// ```no_run
/// use video_hasher::{SamplingRate, VideoHasher};
///
/// let hash = VideoHasher::new()
///     .sampling_rate(SamplingRate::Fps(1.0))
///     .hash("video.mp4")?;
/// hash.save("video.vpdq")?;
/// # Ok::<(), video_hasher::Error>(())
/// ```
#[derive(Debug, Clone)]
pub struct VideoHasher {
    sampling_rate: SamplingRate,
    frame_size: Option<u32>,
    ffmpeg: OsString,
    ffprobe: OsString,
}

impl Default for VideoHasher {
    fn default() -> Self {
        Self {
            sampling_rate: SamplingRate::Auto,
            frame_size: Some(DEFAULT_FRAME_SIZE),
            ffmpeg: "ffmpeg".into(),
            ffprobe: "ffprobe".into(),
        }
    }
}

impl VideoHasher {
    /// Creates a hasher with automatic sampling and 512x512 frames.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets how many frames per second are hashed. Defaults to
    /// [`SamplingRate::Auto`].
    pub fn sampling_rate(mut self, rate: SamplingRate) -> Self {
        self.sampling_rate = rate;
        self
    }

    /// Scales frames to `size`x`size` pixels before hashing, or hashes them at
    /// their native resolution when `None`. Defaults to
    /// [`DEFAULT_FRAME_SIZE`].
    pub fn frame_size(mut self, size: Option<u32>) -> Self {
        self.frame_size = size;
        self
    }

    /// Path to the `ffmpeg` executable. Defaults to `ffmpeg` on `PATH`.
    pub fn ffmpeg_path(mut self, path: impl Into<OsString>) -> Self {
        self.ffmpeg = path.into();
        self
    }

    /// Path to the `ffprobe` executable. Defaults to `ffprobe` on `PATH`.
    pub fn ffprobe_path(mut self, path: impl Into<OsString>) -> Self {
        self.ffprobe = path.into();
        self
    }

    /// Reads the duration and frame rate of a video with `ffprobe`.
    pub fn probe(&self, path: impl AsRef<Path>) -> Result<VideoInfo> {
        let path = check_exists(path.as_ref())?;
        let output = Command::new(&self.ffprobe)
            .args(["-v", "error", "-select_streams", "v:0", "-show_entries"])
            .arg("stream=avg_frame_rate,r_frame_rate,duration:format=duration")
            .args(["-of", "flat"])
            .arg(&path)
            .stdin(Stdio::null())
            .output()
            .map_err(|source| tool_not_found(&self.ffprobe, source))?;
        if !output.status.success() {
            return Err(Error::ToolFailed {
                program: lossy(&self.ffprobe),
                message: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            });
        }
        parse_probe(&String::from_utf8_lossy(&output.stdout))
            .ok_or_else(|| Error::NoVideoStream(path.clone()))
    }

    /// Hashes a video file.
    pub fn hash(&self, path: impl AsRef<Path>) -> Result<VideoHash> {
        self.hash_with(path, |_| {})
    }

    /// Hashes a video file, calling `on_frame` after each frame is hashed.
    pub fn hash_with<F>(&self, path: impl AsRef<Path>, mut on_frame: F) -> Result<VideoHash>
    where
        F: FnMut(Progress<'_>),
    {
        if self.frame_size.is_some_and(|s| s < 5) {
            return Err(Error::InvalidOption(
                "frame size must be at least 5 pixels".into(),
            ));
        }
        let path = check_exists(path.as_ref())?;
        let info = self.probe(&path)?;
        let rate = self.sampling_rate.resolve(info.duration, info.frame_rate);

        let mut filter = format!("fps={rate:.10}");
        if let Some(size) = self.frame_size {
            filter.push_str(&format!(",scale={size}:{size}:flags=area"));
        }

        let mut cmd = Command::new(&self.ffmpeg);
        cmd.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-i"])
            .arg(&path)
            .args(["-map", "0:v:0", "-an", "-sn", "-dn", "-vf"])
            .arg(&filter)
            // PPM frames carry their own dimensions, so frames of any size
            // (including rotated or resolution-changing streams) decode safely.
            .args([
                "-pix_fmt",
                "rgb24",
                "-c:v",
                "ppm",
                "-f",
                "image2pipe",
                "pipe:1",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = ChildGuard(
            cmd.spawn()
                .map_err(|source| tool_not_found(&self.ffmpeg, source))?,
        );
        let stderr = spawn_stderr_reader(child.0.stderr.take());
        let mut stdout = BufReader::with_capacity(1 << 20, child.0.stdout.take().unwrap());

        let mut frames = Vec::new();
        let mut index: u64 = 0;
        let decode_result: Result<()> = (|| {
            while let Some((w, h, rgb)) = read_ppm(&mut stdout)? {
                let timestamp = index as f64 / rate;
                index += 1;
                let Some((hash, quality)) = hash_rgb(w, h, rgb) else {
                    continue;
                };
                let frame_number = match info.frame_rate {
                    Some(fps) => (timestamp * fps).round() as u64,
                    None => index - 1,
                };
                frames.push(FrameHash {
                    frame_number,
                    quality,
                    hash,
                    timestamp,
                });
                on_frame(Progress {
                    info: &info,
                    sample_rate: rate,
                    frames_hashed: frames.len(),
                    frame: frames.last().unwrap(),
                });
            }
            Ok(())
        })();

        if decode_result.is_err() {
            let _ = child.0.kill();
        }
        let status = child.0.wait()?;
        let stderr = stderr.join().unwrap_or_default();
        decode_result?;
        if !status.success() {
            return Err(Error::ToolFailed {
                program: lossy(&self.ffmpeg),
                message: if stderr.trim().is_empty() {
                    format!("exited with {status}")
                } else {
                    stderr.trim().to_owned()
                },
            });
        }
        if frames.is_empty() {
            return Err(Error::NoVideoStream(path));
        }
        Ok(VideoHash::new(frames))
    }
}

/// Hashes a video with default settings (automatic sampling rate).
pub fn hash_video(path: impl AsRef<Path>) -> Result<VideoHash> {
    VideoHasher::new().hash(path)
}

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Ok(None) = self.0.try_wait() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn check_exists(path: &Path) -> Result<PathBuf> {
    if path.exists() {
        Ok(path.to_path_buf())
    } else {
        Err(Error::VideoNotFound(path.to_path_buf()))
    }
}

fn lossy(s: &OsString) -> String {
    s.to_string_lossy().into_owned()
}

fn tool_not_found(program: &OsString, source: std::io::Error) -> Error {
    Error::ToolNotFound {
        program: lossy(program),
        source,
    }
}

fn spawn_stderr_reader(stderr: Option<impl Read + Send + 'static>) -> JoinHandle<String> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut s) = stderr {
            // Keep at most 64 KiB of diagnostics, but drain everything so
            // ffmpeg never blocks on a full pipe.
            let mut chunk = [0u8; 8192];
            while let Ok(n) = s.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                if buf.len() < 64 * 1024 {
                    buf.extend_from_slice(&chunk[..n]);
                }
            }
        }
        String::from_utf8_lossy(&buf).into_owned()
    })
}

/// Parses `ffprobe -of flat` output. Returns `None` if no video stream is
/// present.
fn parse_probe(out: &str) -> Option<VideoInfo> {
    let mut has_stream = false;
    let (mut avg, mut r, mut stream_dur, mut format_dur) = (None, None, None, None);
    for line in out.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim().trim_matches('"');
        if key.starts_with("streams.stream.") {
            has_stream = true;
        }
        if key.ends_with(".avg_frame_rate") {
            avg = parse_rational(value);
        } else if key.ends_with(".r_frame_rate") {
            r = parse_rational(value);
        } else if key.starts_with("streams.") && key.ends_with(".duration") {
            stream_dur = parse_positive(value);
        } else if key == "format.duration" {
            format_dur = parse_positive(value);
        }
    }
    has_stream.then_some(VideoInfo {
        duration: format_dur.or(stream_dur),
        frame_rate: avg.or(r),
    })
}

fn parse_positive(s: &str) -> Option<f64> {
    s.parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0)
}

fn parse_rational(s: &str) -> Option<f64> {
    match s.split_once('/') {
        Some((n, d)) => {
            let (n, d) = (n.parse::<f64>().ok()?, d.parse::<f64>().ok()?);
            parse_positive(&(n / d).to_string())
        }
        None => parse_positive(s),
    }
}

/// Reads one binary PPM (P6, 8-bit) image. Returns `Ok(None)` at a clean
/// end of stream.
fn read_ppm<R: BufRead>(r: &mut R) -> Result<Option<(u32, u32, Vec<u8>)>> {
    let Some(magic) = read_token(r)? else {
        return Ok(None);
    };
    let bad = |msg: &str| Error::ToolFailed {
        program: "ffmpeg".into(),
        message: format!("unexpected frame data: {msg}"),
    };
    if magic != "P6" {
        return Err(bad("expected a P6 PPM header"));
    }
    let mut next_num = || -> Result<u32> {
        read_token(r)?
            .and_then(|t| t.parse().ok())
            .ok_or_else(|| bad("truncated PPM header"))
    };
    let (w, h, max) = (next_num()?, next_num()?, next_num()?);
    if max != 255 {
        return Err(bad("only 8-bit PPM frames are supported"));
    }
    // A single whitespace byte separates the header from the pixel data;
    // read_token already consumed it.
    let len = (w as usize)
        .checked_mul(h as usize)
        .and_then(|n| n.checked_mul(3))
        .ok_or_else(|| bad("frame too large"))?;
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf).map_err(|e| {
        if e.kind() == ErrorKind::UnexpectedEof {
            bad("truncated frame")
        } else {
            Error::Io(e)
        }
    })?;
    Ok(Some((w, h, buf)))
}

/// Reads a whitespace-delimited ASCII token, skipping `#` comments, and
/// consumes exactly one trailing whitespace byte.
fn read_token<R: BufRead>(r: &mut R) -> Result<Option<String>> {
    let mut token = String::new();
    let mut byte = [0u8; 1];
    loop {
        if r.read(&mut byte)? == 0 {
            return Ok((!token.is_empty()).then_some(token));
        }
        let c = byte[0];
        if c.is_ascii_whitespace() {
            if token.is_empty() {
                continue;
            }
            return Ok(Some(token));
        }
        if c == b'#' && token.is_empty() {
            let mut skip = Vec::new();
            r.read_until(b'\n', &mut skip)?;
            continue;
        }
        token.push(c as char);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_probe_output() {
        let out = "streams.stream.0.r_frame_rate=\"30000/1001\"\n\
                   streams.stream.0.avg_frame_rate=\"30000/1001\"\n\
                   streams.stream.0.duration=\"12.345\"\n\
                   format.duration=\"12.400000\"\n";
        let info = parse_probe(out).unwrap();
        assert_eq!(info.duration, Some(12.4));
        assert!((info.frame_rate.unwrap() - 29.97).abs() < 0.01);

        let no_fmt = "streams.stream.0.avg_frame_rate=\"0/0\"\n\
                      streams.stream.0.r_frame_rate=\"25/1\"\n\
                      streams.stream.0.duration=\"N/A\"\n\
                      format.duration=\"N/A\"\n";
        let info = parse_probe(no_fmt).unwrap();
        assert_eq!(info.duration, None);
        assert_eq!(info.frame_rate, Some(25.0));

        assert!(parse_probe("format.duration=\"3.0\"\n").is_none());
    }

    #[test]
    fn reads_ppm_stream() {
        let mut data = b"P6\n2 1\n255\n".to_vec();
        data.extend_from_slice(&[1, 2, 3, 4, 5, 6]);
        data.extend_from_slice(b"P6\n# comment\n1 1\n255\n");
        data.extend_from_slice(&[32, 10, 9]); // pixel bytes that look like whitespace
        let mut r = &data[..];
        assert_eq!(
            read_ppm(&mut r).unwrap(),
            Some((2, 1, vec![1, 2, 3, 4, 5, 6]))
        );
        assert_eq!(read_ppm(&mut r).unwrap(), Some((1, 1, vec![32, 10, 9])));
        assert_eq!(read_ppm(&mut r).unwrap(), None);

        let truncated = b"P6\n2 2\n255\n\x00\x00";
        assert!(read_ppm(&mut &truncated[..]).is_err());
    }

    #[test]
    fn missing_file() {
        let err = VideoHasher::new().hash("does/not/exist.mp4").unwrap_err();
        assert!(matches!(err, Error::VideoNotFound(_)));
    }
}
