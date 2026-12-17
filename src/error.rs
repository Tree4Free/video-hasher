use std::path::PathBuf;

/// Errors produced by this crate.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// An I/O error, e.g. while reading or writing a hash file.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// The video file does not exist.
    #[error("video file not found: {}", .0.display())]
    VideoNotFound(PathBuf),

    /// `ffmpeg` or `ffprobe` could not be started.
    #[error("failed to run `{program}` (is FFmpeg installed and on PATH?): {source}")]
    ToolNotFound {
        /// The program that failed to start.
        program: String,
        /// The underlying error.
        source: std::io::Error,
    },

    /// `ffmpeg` or `ffprobe` exited with an error.
    #[error("`{program}` failed: {message}")]
    ToolFailed {
        /// The program that failed.
        program: String,
        /// What it printed on stderr, or a description of the failure.
        message: String,
    },

    /// The input does not contain a decodable video stream.
    #[error("no video stream found in {}", .0.display())]
    NoVideoStream(PathBuf),

    /// An option has an invalid value.
    #[error("invalid option: {0}")]
    InvalidOption(String),

    /// A hash or hash-file line could not be parsed.
    #[error("parse error: {0}")]
    Parse(String),
}

/// Convenience result type for this crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;
