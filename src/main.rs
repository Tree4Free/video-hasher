use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;
use video_hasher::{SamplingRate, VideoHasher, DEFAULT_FRAME_SIZE};

/// Compute the vPDQ perceptual hash of a video and write it to a hash file.
///
/// Requires `ffmpeg` and `ffprobe` (https://ffmpeg.org) on PATH.
#[derive(Parser, Debug)]
#[command(version, about, long_about)]
struct Cli {
    /// Video file to hash.
    video: PathBuf,

    /// Where to write the hash file. Defaults to the video path with
    /// `.vpdq` appended (e.g. `clip.mp4.vpdq`). Use `-` for stdout.
    #[arg(short, long, value_name = "PATH")]
    output: Option<PathBuf>,

    /// Frames per second to hash: a number (`2`, `0.5`), a fraction (`1/5`
    /// = one frame every 5 seconds) or `auto` to choose from the video's
    /// duration (2 fps up to 1 min, 1 fps up to 10 min, 0.5 fps up to
    /// 30 min, 0.25 fps up to 2 h, then about 1800 frames in total).
    #[arg(short = 'r', long, value_name = "FPS", default_value = "auto")]
    sample_rate: SamplingRate,

    /// Hash one frame every N seconds instead of giving a rate.
    #[arg(
        short = 'i',
        long,
        value_name = "SECONDS",
        conflicts_with = "sample_rate"
    )]
    interval: Option<f64>,

    /// Scale frames to NxN pixels before hashing (0 = native resolution).
    #[arg(long, value_name = "N", default_value_t = DEFAULT_FRAME_SIZE)]
    frame_size: u32,

    /// Path to the ffmpeg executable.
    #[arg(long, value_name = "PATH", default_value = "ffmpeg")]
    ffmpeg: PathBuf,

    /// Path to the ffprobe executable.
    #[arg(long, value_name = "PATH", default_value = "ffprobe")]
    ffprobe: PathBuf,

    /// Overwrite the output file if it exists.
    #[arg(short, long)]
    force: bool,

    /// Don't print progress or a summary.
    #[arg(short, long)]
    quiet: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn default_output(video: &Path) -> PathBuf {
    let mut s = video.as_os_str().to_owned();
    s.push(".vpdq");
    PathBuf::from(s)
}

fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    let rate = match cli.interval {
        Some(secs) => SamplingRate::every_seconds(secs)?,
        None => cli.sample_rate,
    };
    let output = cli.output.unwrap_or_else(|| default_output(&cli.video));
    let to_stdout = output.as_os_str() == "-";
    if !to_stdout && output.exists() && !cli.force {
        return Err(format!(
            "{} already exists (use --force to overwrite)",
            output.display()
        )
        .into());
    }

    let hasher = VideoHasher::new()
        .sampling_rate(rate)
        .frame_size((cli.frame_size > 0).then_some(cli.frame_size))
        .ffmpeg_path(cli.ffmpeg)
        .ffprobe_path(cli.ffprobe);

    let show_progress = !cli.quiet && io::stderr().is_terminal();
    let mut used_rate = None;
    let hash = hasher.hash_with(&cli.video, |p| {
        used_rate = Some(p.sample_rate);
        if show_progress {
            let total = p
                .info
                .duration
                .map(|d| format!(" / {d:.1}s"))
                .unwrap_or_default();
            eprint!(
                "\rhashed {} frames ({:.1}s{total})   ",
                p.frames_hashed, p.frame.timestamp
            );
            let _ = io::stderr().flush();
        }
    })?;
    if show_progress {
        eprintln!();
    }

    if to_stdout {
        hash.write_to(io::stdout().lock())?;
    } else {
        hash.save(&output)?;
    }

    if !cli.quiet {
        let rate = used_rate.unwrap_or_default();
        eprintln!(
            "{} frames hashed at {} fps -> {}",
            hash.len(),
            format_rate(rate),
            if to_stdout {
                "stdout".to_string()
            } else {
                output.display().to_string()
            }
        );
    }
    Ok(())
}

fn format_rate(rate: f64) -> String {
    let s = format!("{rate:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}
