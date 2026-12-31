//! The profile's photo. A phone's picture says where and when it was taken and on which device, and
//! which way up it is; what is kept and exported is the picture alone, turned the right way.

use std::io::Cursor;
use std::path::Path;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::{DynamicImage, ImageDecoder as _, ImageEncoder as _, ImageFormat, ImageReader};
use rusqlite::{Connection, OptionalExtension};

use super::MAX_FILE;
use crate::{Error, Result};

/// Reads a JPEG or PNG into the profile; `None` removes the photo.
pub fn set_photo(conn: &Connection, file: Option<&Path>) -> Result<()> {
    let bytes = match file {
        Some(path) => {
            if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_FILE) {
                return Err(Error::Rule(
                    "The photo is larger than 20 MB, the most Bagel keeps inside. Save a smaller copy and choose that."
                        .into(),
                ));
            }
            let bytes = std::fs::read(path)?;
            if photo_extension(&bytes).is_none() {
                return Err(Error::Rule(
                    "The photo must be a JPEG or PNG file. Save it as one and choose it again."
                        .into(),
                ));
            }
            Some(alone(bytes)?)
        }
        None => None,
    };
    if conn.execute("UPDATE cv_profile SET photo = ?1 WHERE id = 1", [bytes])? == 0 {
        return Err(Error::Rule(
            "Save your name in the profile first, then add the photo.".into(),
        ));
    }
    Ok(())
}

pub fn photo(conn: &Connection) -> Result<Option<Vec<u8>>> {
    Ok(conn
        .query_row("SELECT photo FROM cv_profile WHERE id = 1", [], |r| {
            r.get(0)
        })
        .optional()?
        .flatten())
}

/// `jpg` or `png` from the file's first bytes.
pub(crate) fn photo_extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG") {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else {
        None
    }
}

/// The photo as it is exported: one stored before photos were cleaned is cleaned here.
pub(crate) fn printed_photo(conn: &Connection) -> Result<Option<Vec<u8>>> {
    photo(conn)?.map(alone).transpose()
}

/// The picture without anything about it; one that has nothing else is left as it is.
fn alone(bytes: Vec<u8>) -> Result<Vec<u8>> {
    if is_clean(&bytes) {
        return Ok(bytes);
    }
    write_again(&bytes).map_err(|_| {
        Error::Rule(
            "Bagel can't read this photo. Open it in a photo app, save it again as a JPEG or PNG, \
             and choose that copy as your photo."
                .into(),
        )
    })
}

/// Whether a file holds a picture and nothing about it, as `write_again` leaves it.
fn is_clean(bytes: &[u8]) -> bool {
    if photo_extension(bytes) == Some("png") {
        return png_is_clean(bytes);
    }
    // JPEG: segments of a mark, a length and data, up to the start of the picture
    let mut at = 2;
    while let Some(&[0xFF, mark, high, low]) = bytes.get(at..at + 4) {
        match mark {
            // the picture starts, and nothing comes after it
            0xDA => return bytes.ends_with(&[0xFF, 0xD9]),
            // APP0 is the format's own, APP2 a colour profile
            0xE2 if !bytes[at + 4..].starts_with(b"ICC_PROFILE") => return false,
            0xE1 | 0xE3..=0xEF | 0xFE => return false,
            _ => at += 2 + usize::from(u16::from_be_bytes([high, low])),
        }
    }
    false
}

/// PNG: chunks of a length, a name, data and a checksum.
fn png_is_clean(bytes: &[u8]) -> bool {
    let mut at = 8;
    while let Some(&[a, b, c, d, ref name @ ..]) = bytes.get(at..at + 8) {
        match name {
            b"IEND" => return at + 12 == bytes.len(),
            b"IHDR" | b"PLTE" | b"tRNS" | b"IDAT" | b"iCCP" | b"sRGB" | b"gAMA" | b"cHRM" => {}
            _ => return false,
        }
        at += 12 + u32::from_be_bytes([a, b, c, d]) as usize;
    }
    false
}

/// The picture in the format it had, without the data beside it, turned as that data says.
fn write_again(bytes: &[u8]) -> image::ImageResult<Vec<u8>> {
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let png = reader.format() == Some(ImageFormat::Png);
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    let profile = decoder.icc_profile()?;
    let mut picture = DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(orientation);
    // Colours of a phone's wide screen need their profile. One for print colours doesn't fit the
    // picture any more, which is RGB now.
    let kind: &[u8] = if picture.color().has_color() {
        b"RGB "
    } else {
        b"GRAY"
    };
    let profile = profile.filter(|p| p.get(16..20) == Some(kind));
    let mut out = Vec::new();
    if png {
        let mut to = PngEncoder::new(&mut out);
        if let Some(p) = profile {
            let _ = to.set_icc_profile(p);
        }
        picture.write_with_encoder(to)?;
    } else {
        let mut to = JpegEncoder::new_with_quality(&mut out, 92);
        if let Some(p) = profile {
            let _ = to.set_icc_profile(p);
        }
        picture.write_with_encoder(to)?;
    }
    Ok(out)
}

/// A small picture of one shade of grey, for the tests.
#[cfg(test)]
pub(crate) fn picture(format: ImageFormat, shade: u8) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    DynamicImage::from(image::RgbImage::from_pixel(8, 4, image::Rgb([shade; 3])))
        .write_to(&mut out, format)
        .unwrap();
    out.into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cv::{Profile, set_profile};
    use crate::db;

    fn holds(bytes: &[u8], text: &str) -> bool {
        bytes.windows(text.len()).any(|w| w == text.as_bytes())
    }

    /// `picture` as a phone writes it: with an Exif block that says "turn me" and where it was.
    fn from_a_phone() -> Vec<u8> {
        let mut exif =
            b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0".to_vec();
        exif.extend(b"22.28 N 114.13 E");
        let length = u16::try_from(exif.len() + 2).unwrap().to_be_bytes();
        let plain = picture(ImageFormat::Jpeg, 90);
        [&plain[..2], &[0xFF, 0xE1], &length, &exif, &plain[2..]].concat()
    }

    #[test]
    fn a_photo_is_kept_without_what_the_phone_adds() {
        let c = db::open_in_memory().unwrap();
        let named = Profile {
            name: "Chan Tai Man".into(),
            ..Profile::default()
        };
        set_profile(&c, &named).unwrap();
        let file = std::env::temp_dir().join(format!("bagel-phone-{}.jpg", std::process::id()));
        std::fs::write(&file, from_a_phone()).unwrap();
        set_photo(&c, Some(&file)).unwrap();
        std::fs::remove_file(file).unwrap();
        let kept = photo(&c).unwrap().unwrap();
        assert!(!holds(&kept, "114.13") && !holds(&kept, "Exif"));
        let size = image::load_from_memory(&kept).unwrap();
        assert_eq!((size.width(), size.height()), (4, 8), "turned");

        // one stored earlier is cleaned on its way out, and a clean one is not touched
        c.execute("UPDATE cv_profile SET photo = ?1", [from_a_phone()])
            .unwrap();
        let printed = printed_photo(&c).unwrap().unwrap();
        assert_eq!(printed, kept);
        assert_eq!(alone(printed.clone()).unwrap(), printed);
        let png = picture(ImageFormat::Png, 90);
        assert_eq!(alone(png.clone()).unwrap(), png);
        // a second picture after the end, as some phones add
        let mut two = kept.clone();
        two.extend(b"more 114.13 E");
        assert!(!holds(&alone(two).unwrap(), "114.13"));
        assert!(alone(b"\xFF\xD8\xFF broken".to_vec()).is_err());
    }
}
