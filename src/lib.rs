//! Compute [vPDQ](https://github.com/facebook/ThreatExchange/tree/main/vpdq)
//! perceptual hashes of videos.
//!
//! vPDQ samples frames from a video and computes a
//! [PDQ](https://github.com/facebook/ThreatExchange/tree/main/pdq) hash for
//! each one. Two videos are considered similar when a large share of their
//! frame hashes are within a small Hamming distance of each other, which
//! survives re-encoding, resizing, cropping borders and similar edits.
//!
//! Per-frame hashing is done by the [`pdqhash`] crate; video decoding uses
//! the `ffmpeg` and `ffprobe` command-line tools, which must be installed.
//!
//! # Example
//!
//! ```no_run
//! use video_hasher::{MatchOptions, SamplingRate, VideoHash, VideoHasher};
//!
//! // Automatic sampling rate, chosen from the video's duration.
//! let a = video_hasher::hash_video("original.mp4")?;
//! a.save("original.vpdq")?;
//!
//! // Or configure the sampling rate explicitly (here: one frame per second).
//! let b = VideoHasher::new()
//!     .sampling_rate(SamplingRate::Fps(1.0))
//!     .hash("reupload.mp4")?;
//!
//! let result = a.compare(&b, &MatchOptions::default());
//! println!(
//!     "{:.1}% of a matches b, {:.1}% of b matches a",
//!     result.query_match_percent, result.compared_match_percent
//! );
//! # Ok::<(), video_hasher::Error>(())
//! ```
//!
//! # Hash file format
//!
//! [`VideoHash::save`] writes the text format used by Meta's ThreatExchange
//! vPDQ tools, one line per sampled frame:
//!
//! ```text
//! frame_number,quality,pdq_hash_hex,timestamp_seconds
//! 0,100,f8f8f0cee0f4a84f06370a22038f63f0b36e2ed596621e1d33e6b39c4e9c9b22,0.000
//! ```

#![warn(missing_docs)]

mod error;
mod pdq;
mod sampling;
mod video;
mod vpdq;

pub use error::{Error, Result};
pub use pdq::{hash_image, hash_rgb, PdqHash, PDQ_HASH_BYTES};
pub use sampling::{auto_sample_rate, SamplingRate, AUTO_MAX_FRAMES};
pub use video::{hash_video, Progress, VideoHasher, VideoInfo, DEFAULT_FRAME_SIZE};
pub use vpdq::{FrameHash, MatchOptions, MatchResult, VideoHash};

/// Re-export of the `image` crate version used by [`hash_image`].
pub use pdqhash::image;
