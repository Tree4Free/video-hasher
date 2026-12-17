use std::fmt;
use std::str::FromStr;

use crate::error::Error;

/// How many frames per second to sample from a video.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum SamplingRate {
    /// Choose a rate from the video's duration (see [`auto_sample_rate`]).
    #[default]
    Auto,
    /// Sample this many frames per second (e.g. `0.5` = one frame every 2 s).
    Fps(f64),
}

impl SamplingRate {
    /// Samples one frame every `seconds` seconds.
    pub fn every_seconds(seconds: f64) -> Result<Self, Error> {
        if !(seconds.is_finite() && seconds > 0.0) {
            return Err(Error::InvalidOption(format!(
                "sampling interval must be a positive number of seconds, got {seconds}"
            )));
        }
        Ok(SamplingRate::Fps(1.0 / seconds))
    }

    /// Samples `fps` frames per second.
    pub fn fps(fps: f64) -> Result<Self, Error> {
        if !(fps.is_finite() && fps > 0.0) {
            return Err(Error::InvalidOption(format!(
                "sampling rate must be a positive number of frames per second, got {fps}"
            )));
        }
        Ok(SamplingRate::Fps(fps))
    }

    /// Resolves this setting to a concrete frames-per-second value.
    ///
    /// `duration` and `source_fps` come from probing the video and may be
    /// unknown. The result never exceeds the source frame rate, because
    /// sampling faster would only produce duplicate frames.
    pub fn resolve(&self, duration: Option<f64>, source_fps: Option<f64>) -> f64 {
        let rate = match *self {
            SamplingRate::Fps(fps) => fps,
            SamplingRate::Auto => duration.map_or(1.0, auto_sample_rate),
        };
        match source_fps {
            Some(src) if src.is_finite() && src > 0.0 => rate.min(src),
            _ => rate,
        }
    }
}

impl fmt::Display for SamplingRate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SamplingRate::Auto => f.write_str("auto"),
            SamplingRate::Fps(fps) => write!(f, "{fps}"),
        }
    }
}

impl FromStr for SamplingRate {
    type Err = Error;

    /// Parses `auto`, a number of frames per second (`2`, `0.5`), or a
    /// fraction (`1/5` = one frame every five seconds).
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        if s.eq_ignore_ascii_case("auto") {
            return Ok(SamplingRate::Auto);
        }
        let bad = || Error::InvalidOption(format!("invalid sampling rate {s:?}"));
        let fps = match s.split_once('/') {
            Some((n, d)) => {
                let n: f64 = n.trim().parse().map_err(|_| bad())?;
                let d: f64 = d.trim().parse().map_err(|_| bad())?;
                n / d
            }
            None => s.parse().map_err(|_| bad())?,
        };
        SamplingRate::fps(fps)
    }
}

/// Upper bound on the number of frames hashed for very long videos when the
/// sampling rate is chosen automatically.
pub const AUTO_MAX_FRAMES: f64 = 1800.0;

/// Picks a sampling rate (frames per second) from a video's duration.
///
/// Short clips are sampled densely so they still produce enough hashes to
/// match on, while long videos are sampled sparsely to keep hashing fast and
/// hash files small:
///
/// | duration          | rate                  |
/// |-------------------|-----------------------|
/// | up to 1 minute    | 2 fps                 |
/// | up to 10 minutes  | 1 fps                 |
/// | up to 30 minutes  | 0.5 fps (every 2 s)   |
/// | up to 2 hours     | 0.25 fps (every 4 s)  |
/// | longer            | about 1800 frames in total, at least one frame every 30 s |
pub fn auto_sample_rate(duration_secs: f64) -> f64 {
    if !(duration_secs.is_finite() && duration_secs > 0.0) {
        return 1.0;
    }
    match duration_secs {
        d if d <= 60.0 => 2.0,
        d if d <= 600.0 => 1.0,
        d if d <= 1800.0 => 0.5,
        d if d <= 7200.0 => 0.25,
        d => (AUTO_MAX_FRAMES / d).max(1.0 / 30.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_tiers() {
        assert_eq!(auto_sample_rate(10.0), 2.0);
        assert_eq!(auto_sample_rate(60.0), 2.0);
        assert_eq!(auto_sample_rate(61.0), 1.0);
        assert_eq!(auto_sample_rate(1200.0), 0.5);
        assert_eq!(auto_sample_rate(3600.0), 0.25);
        assert_eq!(auto_sample_rate(7200.0), 0.25);
        // 3 hours -> 1800 frames over 10800 s
        assert!((auto_sample_rate(10800.0) - 1.0 / 6.0).abs() < 1e-9);
        // Extremely long -> clamped to one frame every 30 s
        assert!((auto_sample_rate(1e6) - 1.0 / 30.0).abs() < 1e-9);
        assert_eq!(auto_sample_rate(f64::NAN), 1.0);
        assert_eq!(auto_sample_rate(0.0), 1.0);
    }

    #[test]
    fn auto_rate_is_monotonic() {
        let mut prev = f64::INFINITY;
        let mut d = 1.0;
        while d < 1e6 {
            let r = auto_sample_rate(d);
            assert!(r <= prev, "rate increased at {d}s");
            prev = r;
            d *= 1.1;
        }
    }

    #[test]
    fn resolve_caps_at_source_fps() {
        assert_eq!(SamplingRate::Fps(60.0).resolve(None, Some(25.0)), 25.0);
        assert_eq!(SamplingRate::Auto.resolve(Some(5.0), Some(1.0)), 1.0);
        assert_eq!(SamplingRate::Auto.resolve(None, None), 1.0);
        assert_eq!(SamplingRate::Fps(3.0).resolve(Some(5.0), None), 3.0);
    }

    #[test]
    fn parse() {
        assert_eq!("auto".parse::<SamplingRate>().unwrap(), SamplingRate::Auto);
        assert_eq!("2".parse::<SamplingRate>().unwrap(), SamplingRate::Fps(2.0));
        assert_eq!(
            "0.5".parse::<SamplingRate>().unwrap(),
            SamplingRate::Fps(0.5)
        );
        assert_eq!(
            "1/4".parse::<SamplingRate>().unwrap(),
            SamplingRate::Fps(0.25)
        );
        assert!("0".parse::<SamplingRate>().is_err());
        assert!("-1".parse::<SamplingRate>().is_err());
        assert!("1/0".parse::<SamplingRate>().is_err());
        assert!("fast".parse::<SamplingRate>().is_err());
    }
}
