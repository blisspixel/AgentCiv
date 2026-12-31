//! A file offer is an inert, complete message body. Only a recorded event can
//! receive bytes. Neither a label nor an offer is a download instruction.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Cursor, Read};
use std::path::Path;

pub const CAPABILITY: &str = "attachments.v1";
pub const PREFIX: &str = "File offer v1 ";
pub const MAX_BYTES: u64 = 128 * 1024 * 1024;
pub const CHUNK: u64 = 1024 * 1024;
pub const MAX_IMAGE: u64 = 16 * 1024 * 1024;
const MAX_EDGE: u32 = 4096;
const MAX_PIXELS: u32 = 8_000_000;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    pub name: String,
    pub media_type: String,
    pub bytes: u64,
    pub sha256: String,
}

pub fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
pub fn key(id: &str) -> Option<&str> {
    let hex = id.strip_prefix("event:")?;
    (hex.len() == 32 && lower_hex(hex)).then_some(hex)
}
fn lower_hex(v: &str) -> bool {
    v.bytes()
        .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}
fn kind(name: &str) -> Option<&'static str> {
    if name.is_empty()
        || name.len() > 160
        || name.starts_with('.')
        || name.trim() != name
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || " _-.()".contains(c))
    {
        return None;
    }
    match name.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "md" => Some("text/markdown"),
        "txt" => Some("text/plain"),
        "mp3" => Some("audio/mpeg"),
        "wav" => Some("audio/wav"),
        "png" => Some("image/png"),
        _ => None,
    }
}
impl Offer {
    pub fn valid(&self) -> bool {
        kind(&self.name) == Some(self.media_type.as_str())
            && (1..=MAX_BYTES).contains(&self.bytes)
            && (self.media_type != "image/png" || self.bytes <= MAX_IMAGE)
            && self.sha256.len() == 64
            && lower_hex(&self.sha256)
    }
    pub fn parse(text: &str) -> Option<Self> {
        let raw = text.strip_prefix(PREFIX)?;
        if raw.len() > 768 || raw.contains(['\n', '\r']) {
            return None;
        }
        let offer: Self = serde_json::from_str(raw).ok()?;
        offer.valid().then_some(offer)
    }
    pub fn text(&self) -> String {
        format!(
            "{PREFIX}{}",
            serde_json::to_string(self).expect("simple fields")
        )
    }
    pub fn matches(&self, data: &[u8]) -> bool {
        self.valid()
            && self.bytes == data.len() as u64
            && digest(data) == self.sha256
            && match self.media_type.as_str() {
                "text/markdown" | "text/plain" => {
                    std::str::from_utf8(data).is_ok() && !data.contains(&0)
                }
                "image/png" => plain_png(data),
                "audio/wav" => data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WAVE"),
                "audio/mpeg" => {
                    data.starts_with(b"ID3")
                        || (data.len() > 3 && data[0] == 0xff && data[1] & 0xe0 == 0xe0)
                }
                _ => false,
            }
    }
}
fn dimensions(w: u32, h: u32) -> bool {
    (1..=MAX_EDGE).contains(&w) && (1..=MAX_EDGE).contains(&h) && w * h <= MAX_PIXELS
}
// Only accept stripped, non-animated pictures. The host never decompresses a
// peer's image. The viewer must independently check dimensions and allocation.
fn plain_png(data: &[u8]) -> bool {
    let Some(mut rest) = data.strip_prefix(b"\x89PNG\r\n\x1a\n") else {
        return false;
    };
    let mut head = false;
    let mut pixels = false;
    while rest.len() >= 12 {
        let size = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        if size > rest.len() - 12 {
            return false;
        }
        match &rest[4..8] {
            b"IHDR" if !head && size == 13 => {
                let w = u32::from_be_bytes(rest[8..12].try_into().unwrap());
                let h = u32::from_be_bytes(rest[12..16].try_into().unwrap());
                if !dimensions(w, h) || rest[16..21] != [8, 6, 0, 0, 0] {
                    return false;
                }
                head = true;
            }
            b"IDAT" if head => pixels = true,
            b"IEND" => return pixels && size == 0 && rest.len() == 12,
            _ => return false,
        }
        rest = &rest[size + 12..];
    }
    false
}
pub fn picture(data: &[u8]) -> Option<image::RgbaImage> {
    use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
    if data.len() as u64 > MAX_IMAGE {
        return None;
    }
    let format = image::guess_format(data).ok()?;
    if !matches!(format, ImageFormat::Png | ImageFormat::Jpeg) {
        return None;
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_EDGE);
    limits.max_image_height = Some(MAX_EDGE);
    limits.max_alloc = Some(64 * 1024 * 1024);
    let reader = || {
        let mut r = ImageReader::with_format(Cursor::new(data), format);
        r.limits(limits.clone());
        r
    };
    let orientation = {
        let mut decoder = reader().into_decoder().ok()?;
        let (w, h) = decoder.dimensions();
        if !dimensions(w, h) {
            return None;
        }
        decoder.orientation().ok()?
    };
    // Keep the reader's allocation checks. Rotate only the bounded RGBA8
    // raster so a quarter turn needs at most four extra bytes per pixel.
    let mut raster = DynamicImage::ImageRgba8(reader().decode().ok()?.into_rgba8());
    raster.apply_orientation(orientation);
    Some(raster.into_rgba8())
}

pub fn prepare(path: &Path, limit: u64) -> Option<(Offer, Vec<u8>)> {
    // Check before opening so a named pipe cannot block the worker.
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    let mut name = path.file_name()?.to_str()?.to_owned();
    let photo = matches!(
        name.rsplit_once('.')?.1.to_ascii_lowercase().as_str(),
        "jpg" | "jpeg" | "png"
    );
    let cap = if photo {
        MAX_IMAGE
    } else {
        limit.min(MAX_BYTES)
    };
    if !meta.is_file() || meta.len() > cap || meta.len() == 0 {
        return None;
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    file.take(cap + 1).read_to_end(&mut data).ok()?;
    if data.len() as u64 != meta.len() {
        return None;
    }
    if photo {
        let raster = picture(&data)?;
        data.clear();
        raster
            .write_to(&mut Cursor::new(&mut data), image::ImageFormat::Png)
            .ok()?;
        name = format!("{}.png", name.rsplit_once('.')?.0);
    }
    if data.len() as u64 > limit {
        return None;
    }
    let offer = Offer {
        media_type: kind(&name)?.to_owned(),
        name,
        bytes: data.len() as u64,
        sha256: digest(&data),
    };
    offer.matches(&data).then_some((offer, data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn offer_is_one_complete_untrusted_message() {
        let fixture = include_str!("../../../conformance/fixtures/valid/attachment-offer.json");
        let mut offer: Offer = serde_json::from_str(fixture).unwrap();
        assert!(offer.matches(b"# notes"));
        assert!(!offer.matches(b"# other"));
        assert_eq!(Offer::parse(&offer.text()).unwrap(), offer);
        for invalid in [
            format!("> {}", offer.text()),
            format!("{}\n", offer.text()),
            offer.text().replace("{", r#"{"name":"other.md","#),
            offer
                .text()
                .replace("{", r#"{"url":"https://example.invalid","#),
        ] {
            assert!(Offer::parse(&invalid).is_none());
        }
        for label in [
            "/x.md",
            r"..\x.md",
            "hidden\u{202e}.md",
            " .md",
            "a.mp3",
            "a.md:extra.md",
            ".hidden.md",
            "a.txt",
        ] {
            offer.name = label.into();
            assert!(!offer.valid());
        }
        assert!(key("event:00112233445566778899aabbccddeeff").is_some());
        for invalid in [
            "event:../",
            "event:00112233445566778899AABBCCDDEEFF",
            "00112233445566778899aabbccddeeff",
        ] {
            assert!(key(invalid).is_none());
        }
    }

    #[test]
    fn local_files_must_match_type_and_limits() {
        let dir = tempfile::tempdir().unwrap();
        for (label, data, ok) in [
            ("a.md", &b"**inert**"[..], true),
            ("b.txt", b"\x00", false),
            ("b.txt", b"\xff", false),
            ("c.mp3", b"no", false),
            ("d.wav", b"RIFF1234WAVE", true),
            ("e.mp3", b"ID3abc", true),
            ("f.wav", b"<html>", false),
            ("g.png", b"<svg>", false),
            ("bad.exe", b"# notes", false),
            ("h.md", b"", false),
        ] {
            let path = dir.path().join(label);
            fs::write(&path, data).unwrap();
            assert_eq!(prepare(&path, MAX_BYTES).is_some(), ok);
            assert!(prepare(&path, 1).is_none());
        }
        assert!(prepare(dir.path(), MAX_BYTES).is_none());
    }

    #[test]
    fn photos_apply_orientation_once_before_stripping_metadata() {
        use image::{
            ExtendedColorType, ImageEncoder,
            codecs::{jpeg::JpegEncoder, png::PngEncoder},
        };
        fn encode(mut encoder: impl ImageEncoder, exif: Vec<u8>) {
            let pixels = [0, 45, 90, 135, 180, 225];
            encoder.set_exif_metadata(exif).unwrap();
            encoder
                .write_image(&pixels, 3, 2, ExtendedColorType::L8)
                .unwrap();
        }

        let dir = tempfile::tempdir().unwrap();
        // Index the six pixels in the unrotated, decoded 3 by 2 raster.
        // Compare against decoded pixels because JPEG is lossy.
        for (tag, width, order) in [
            (1, 3, [0, 1, 2, 3, 4, 5]),
            (2, 3, [2, 1, 0, 5, 4, 3]),
            (3, 3, [5, 4, 3, 2, 1, 0]),
            (4, 3, [3, 4, 5, 0, 1, 2]),
            (5, 2, [0, 3, 1, 4, 2, 5]),
            (6, 2, [3, 0, 4, 1, 5, 2]),
            (7, 2, [5, 2, 4, 1, 3, 0]),
            (8, 2, [2, 5, 1, 4, 0, 3]),
            (9, 3, [0, 1, 2, 3, 4, 5]), // Unknown orientation.
        ] {
            // Little-endian TIFF with one SHORT orientation entry (0x0112).
            let mut exif = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
            exif.extend_from_slice(&[tag, 0, 0, 0, 0, 0, 0, 0]);
            for name in ["sample.JPG", "sample.png"] {
                let path = dir.path().join(name);
                let mut input = Vec::new();
                if name.ends_with(".JPG") {
                    encode(JpegEncoder::new(&mut input), exif.clone());
                } else {
                    encode(PngEncoder::new(&mut input), exif.clone());
                }
                let raw = image::load_from_memory(&input).unwrap().into_rgba8();
                let original: Vec<_> = raw.pixels().copied().collect();
                fs::write(&path, input).unwrap();
                let (offer, png) = prepare(&path, MAX_BYTES).unwrap();
                assert_eq!(offer.name, "sample.png");
                assert!(offer.matches(&png)); // Also rejects all ancillary PNG chunks.
                let decoded = picture(&png).unwrap();
                assert_eq!(decoded.dimensions(), (width, 6 / width));
                assert!(
                    decoded.pixels().copied().eq(order.map(|i| original[i])),
                    "{name}, orientation {tag}"
                );
            }
        }
    }

    #[test]
    fn pictures_reencode_only_bounded_pixels() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.jpg");
        image::RgbImage::new(8, 7).save(&path).unwrap();
        let mut jpeg = fs::read(&path).unwrap();
        jpeg.splice(2..2, *b"\xff\xfe\x00\x0egen-location");
        fs::write(&path, jpeg).unwrap();
        let (offer, data) = prepare(&path, MAX_BYTES).unwrap();
        assert_eq!(offer.name, "sample.png");
        assert!(!data.windows(12).any(|w| w == b"gen-location"));
        assert!(offer.matches(&data));
        assert_eq!(picture(&data).unwrap().dimensions(), (8, 7));
        assert!(prepare(&path, 1).is_none());
        // Count metadata and padding against the input cap even for small rasters.
        fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(MAX_IMAGE + 1)
            .unwrap();
        assert!(prepare(&path, MAX_BYTES).is_none());
        let mut other = data.clone();
        other[12..16].copy_from_slice(b"tEXt");
        assert!(!plain_png(&other));
        other = data.clone();
        other[16..20].copy_from_slice(&4097u32.to_be_bytes());
        assert!(!plain_png(&other));
        assert!(!plain_png(&data[..data.len() - 1]));
        assert!(!dimensions(4000, 4000));
        assert!(!dimensions(0, 1));
        assert!(picture(b"<svg/>").is_none());
    }
}
