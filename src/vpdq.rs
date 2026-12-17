use std::collections::HashSet;
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::str::FromStr;

use crate::error::{Error, Result};
use crate::pdq::PdqHash;

/// The PDQ hash of one sampled video frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameHash {
    /// Index of the frame in the source video (estimated from the timestamp
    /// and the source frame rate when frames are sampled).
    pub frame_number: u64,
    /// PDQ quality score, `0..=100`. Frames below ~50 (e.g. solid colours)
    /// are unreliable for matching.
    pub quality: u8,
    /// The frame's PDQ hash.
    pub hash: PdqHash,
    /// Presentation time of the frame in seconds.
    pub timestamp: f64,
}

impl FrameHash {
    /// Formats the frame as one line of a vPDQ hash file (without newline):
    /// `frame_number,quality,hash_hex,timestamp`.
    pub fn to_line(&self) -> String {
        format!(
            "{},{},{},{:.3}",
            self.frame_number, self.quality, self.hash, self.timestamp
        )
    }
}

impl FromStr for FrameHash {
    type Err = Error;

    fn from_str(line: &str) -> Result<Self> {
        let bad = |what: &str| Error::Parse(format!("{what} in vPDQ line {line:?}"));
        let mut parts = line.trim().split(',');
        let (Some(n), Some(q), Some(h), Some(t), None) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            return Err(bad("expected 4 comma-separated fields"));
        };
        let quality: u8 = q.trim().parse().map_err(|_| bad("invalid quality"))?;
        if quality > 100 {
            return Err(bad("quality out of range"));
        }
        Ok(FrameHash {
            frame_number: n.trim().parse().map_err(|_| bad("invalid frame number"))?,
            quality,
            hash: h.parse()?,
            timestamp: t.trim().parse().map_err(|_| bad("invalid timestamp"))?,
        })
    }
}

/// The vPDQ hash of a video: one PDQ hash per sampled frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VideoHash {
    /// Frame hashes in presentation order.
    pub frames: Vec<FrameHash>,
}

impl VideoHash {
    /// Wraps a list of frame hashes.
    pub fn new(frames: Vec<FrameHash>) -> Self {
        Self { frames }
    }

    /// Number of frame hashes.
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    /// Whether there are no frame hashes.
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Writes the hash in the vPDQ text format used by Meta's ThreatExchange
    /// tools: one `frame_number,quality,hash_hex,timestamp` line per frame.
    pub fn write_to<W: Write>(&self, mut w: W) -> Result<()> {
        for f in &self.frames {
            writeln!(w, "{}", f.to_line())?;
        }
        w.flush()?;
        Ok(())
    }

    /// Reads a hash in vPDQ text format. Blank lines and lines starting with
    /// `#` are ignored.
    pub fn read_from<R: Read>(r: R) -> Result<Self> {
        let mut frames = Vec::new();
        for line in BufReader::new(r).lines() {
            let line = line?;
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            frames.push(trimmed.parse()?);
        }
        Ok(Self { frames })
    }

    /// Writes the hash to a file (see [`VideoHash::write_to`]).
    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        self.write_to(BufWriter::new(File::create(path)?))
    }

    /// Reads a hash from a file (see [`VideoHash::read_from`]).
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        Self::read_from(File::open(path)?)
    }

    /// Returns the frames with at least `min_quality`, keeping only the first
    /// occurrence of each distinct hash.
    pub fn unique_hashes(&self, min_quality: u8) -> Vec<PdqHash> {
        let mut seen = HashSet::new();
        self.frames
            .iter()
            .filter(|f| f.quality >= min_quality)
            .filter(|f| seen.insert(f.hash))
            .map(|f| f.hash)
            .collect()
    }

    /// Compares two videos using the vPDQ matching algorithm.
    ///
    /// See [`MatchOptions`] for the thresholds and [`MatchResult`] for the
    /// meaning of the returned percentages.
    pub fn compare(&self, other: &VideoHash, options: &MatchOptions) -> MatchResult {
        let query = self.unique_hashes(options.quality_threshold);
        let target = other.unique_hashes(options.quality_threshold);
        let matches_any = |h: &PdqHash, set: &[PdqHash]| {
            set.iter()
                .any(|o| h.hamming_distance(o) <= options.distance_threshold)
        };
        let pct = |n: usize, total: usize| {
            if total == 0 {
                0.0
            } else {
                n as f64 * 100.0 / total as f64
            }
        };
        let q_matched = query.iter().filter(|h| matches_any(h, &target)).count();
        let t_matched = target.iter().filter(|h| matches_any(h, &query)).count();
        MatchResult {
            query_match_percent: pct(q_matched, query.len()),
            compared_match_percent: pct(t_matched, target.len()),
        }
    }
}

/// Thresholds for [`VideoHash::compare`]. The defaults match the
/// ThreatExchange vPDQ reference implementation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatchOptions {
    /// Frames below this quality are ignored. Default `50`.
    pub quality_threshold: u8,
    /// Maximum Hamming distance for two frame hashes to count as a match.
    /// Default `31`.
    pub distance_threshold: u32,
}

impl Default for MatchOptions {
    fn default() -> Self {
        Self {
            quality_threshold: 50,
            distance_threshold: 31,
        }
    }
}

/// Result of comparing two videos.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MatchResult {
    /// Percentage of the query video's unique frame hashes that match some
    /// frame of the compared video.
    pub query_match_percent: f64,
    /// Percentage of the compared video's unique frame hashes that match some
    /// frame of the query video.
    pub compared_match_percent: f64,
}

impl MatchResult {
    /// Whether both percentages reach `threshold` (e.g. `80.0`).
    pub fn is_match(&self, threshold: f64) -> bool {
        self.query_match_percent >= threshold && self.compared_match_percent >= threshold
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(n: u64, q: u8, byte: u8, t: f64) -> FrameHash {
        FrameHash {
            frame_number: n,
            quality: q,
            hash: PdqHash([byte; 32]),
            timestamp: t,
        }
    }

    #[test]
    fn line_format() {
        let f = frame(25, 100, 0xab, 1.0);
        assert_eq!(f.to_line(), format!("25,100,{},1.000", "ab".repeat(32)));
        assert_eq!(f.to_line().parse::<FrameHash>().unwrap(), f);
    }

    #[test]
    fn file_roundtrip() {
        let v = VideoHash::new(vec![frame(0, 90, 1, 0.0), frame(12, 40, 2, 0.5)]);
        let mut buf = Vec::new();
        v.write_to(&mut buf).unwrap();
        let text = String::from_utf8(buf.clone()).unwrap();
        assert_eq!(text.lines().count(), 2);
        let parsed = VideoHash::read_from(&buf[..]).unwrap();
        assert_eq!(parsed, v);

        let with_comments = format!("# comment\n\n{text}");
        assert_eq!(VideoHash::read_from(with_comments.as_bytes()).unwrap(), v);
    }

    #[test]
    fn parse_errors() {
        assert!("1,2,3".parse::<FrameHash>().is_err());
        assert!(format!("1,101,{},0.0", "00".repeat(32))
            .parse::<FrameHash>()
            .is_err());
        assert!(format!("x,1,{},0.0", "00".repeat(32))
            .parse::<FrameHash>()
            .is_err());
        assert!(format!("1,1,{},0.0,extra", "00".repeat(32))
            .parse::<FrameHash>()
            .is_err());
    }

    #[test]
    fn compare_videos() {
        let a = VideoHash::new(vec![
            frame(0, 100, 0x00, 0.0),
            frame(1, 100, 0x00, 1.0), // duplicate, deduped
            frame(2, 100, 0xff, 2.0),
            frame(3, 10, 0x0f, 3.0), // low quality, ignored
        ]);
        let b = VideoHash::new(vec![frame(0, 100, 0x00, 0.0), frame(1, 100, 0x33, 1.0)]);
        let r = a.compare(&b, &MatchOptions::default());
        assert_eq!(r.query_match_percent, 50.0);
        assert_eq!(r.compared_match_percent, 50.0);
        assert!(!r.is_match(80.0));

        let same = a.compare(&a, &MatchOptions::default());
        assert_eq!(same.query_match_percent, 100.0);
        assert!(same.is_match(100.0));

        let empty = a.compare(&VideoHash::default(), &MatchOptions::default());
        assert_eq!(empty.compared_match_percent, 0.0);
    }
}
