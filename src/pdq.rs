use std::fmt;
use std::str::FromStr;

use crate::error::Error;

/// Number of bytes in a PDQ hash (256 bits).
pub const PDQ_HASH_BYTES: usize = 32;

/// A 256-bit PDQ hash.
///
/// The byte order matches the hexadecimal representation used by Meta's
/// reference implementation, so `to_string()` produces the canonical
/// 64-character hex string.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PdqHash(pub [u8; PDQ_HASH_BYTES]);

impl PdqHash {
    /// Creates a hash from its raw bytes.
    pub const fn from_bytes(bytes: [u8; PDQ_HASH_BYTES]) -> Self {
        Self(bytes)
    }

    /// Returns the raw bytes of the hash.
    pub const fn as_bytes(&self) -> &[u8; PDQ_HASH_BYTES] {
        &self.0
    }

    /// Returns the canonical lowercase hex representation (64 characters).
    pub fn to_hex(&self) -> String {
        self.to_string()
    }

    /// Parses a 64-character hex string.
    pub fn from_hex(hex: &str) -> Result<Self, Error> {
        hex.parse()
    }

    /// Number of differing bits between two hashes (0..=256).
    pub fn hamming_distance(&self, other: &PdqHash) -> u32 {
        self.0
            .iter()
            .zip(other.0.iter())
            .map(|(a, b)| (a ^ b).count_ones())
            .sum()
    }
}

impl fmt::Display for PdqHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for b in &self.0 {
            write!(f, "{b:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for PdqHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PdqHash({self})")
    }
}

impl FromStr for PdqHash {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        if s.len() != PDQ_HASH_BYTES * 2 || !s.is_ascii() {
            return Err(Error::Parse(format!(
                "expected {} hex characters for a PDQ hash, got {:?}",
                PDQ_HASH_BYTES * 2,
                s
            )));
        }
        let mut out = [0u8; PDQ_HASH_BYTES];
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16)
                .map_err(|_| Error::Parse(format!("invalid hex in PDQ hash {s:?}")))?;
        }
        Ok(PdqHash(out))
    }
}

/// Computes the PDQ hash of a single image.
///
/// Returns the hash and its quality score in the range `0..=100`. Images
/// smaller than 5x5 pixels cannot be hashed and yield `None`.
///
/// Images larger than 512x512 are hashed at full size, which is bit-for-bit
/// compatible with Meta's reference implementation but slower. Downscale
/// beforehand if speed matters more than exactness.
pub fn hash_image(image: &pdqhash::image::DynamicImage) -> Option<(PdqHash, u8)> {
    use pdqhash::image::GenericImageView;
    if image.width() < 5 || image.height() < 5 {
        return None;
    }
    let (hash, quality) = pdqhash::generate_pdq_full_size(image);
    Some((PdqHash(hash), quality_to_percent(quality)))
}

/// Computes the PDQ hash of a raw, tightly packed RGB24 buffer.
///
/// Returns `None` if the buffer size does not match `width * height * 3` or
/// the image is smaller than 5x5 pixels.
pub fn hash_rgb(width: u32, height: u32, rgb: Vec<u8>) -> Option<(PdqHash, u8)> {
    let img = pdqhash::image::RgbImage::from_raw(width, height, rgb)?;
    hash_image(&pdqhash::image::DynamicImage::ImageRgb8(img))
}

fn quality_to_percent(q: f32) -> u8 {
    (q.clamp(0.0, 1.0) * 100.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_roundtrip() {
        let hex = "f8f8f0cee0f4a84f06370a22038f63f0b36e2ed596621e1d33e6b39c4e9c9b22";
        let h: PdqHash = hex.parse().unwrap();
        assert_eq!(h.to_hex(), hex);
        assert_eq!(PdqHash::from_hex(&hex.to_uppercase()).unwrap(), h);
    }

    #[test]
    fn rejects_bad_hex() {
        assert!("abc".parse::<PdqHash>().is_err());
        assert!("zz".repeat(32).parse::<PdqHash>().is_err());
    }

    #[test]
    fn hamming() {
        let a = PdqHash([0u8; 32]);
        let mut b = [0u8; 32];
        b[0] = 0b1011;
        b[31] = 0xff;
        assert_eq!(a.hamming_distance(&PdqHash(b)), 11);
        assert_eq!(a.hamming_distance(&a), 0);
        assert_eq!(a.hamming_distance(&PdqHash([0xff; 32])), 256);
    }

    #[test]
    fn tiny_images_are_rejected() {
        assert!(hash_rgb(4, 4, vec![0; 4 * 4 * 3]).is_none());
        assert!(hash_rgb(8, 8, vec![0; 10]).is_none());
    }

    #[test]
    fn hashes_gradient() {
        let (w, h) = (64u32, 64u32);
        let mut buf = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            for x in 0..w {
                let v = ((x * 4) ^ (y * 4)) as u8;
                buf.extend_from_slice(&[v, v, v]);
            }
        }
        let (hash, quality) = hash_rgb(w, h, buf.clone()).unwrap();
        let (hash2, _) = hash_rgb(w, h, buf).unwrap();
        assert_eq!(hash, hash2);
        assert!(quality > 0);
    }
}
