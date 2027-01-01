//! What kind of image a file is, and copies without what a phone hides in a
//! photo, such as the place where it was taken. The colors are never read.

use std::sync::OnceLock;

/// The name of the format, the width and the height.
pub(crate) type Info = (&'static str, u32, u32);

/// The format, the width, the height and the bytes of a smaller copy; `None` if the
/// image is small enough. It has at most this many points on each side.
pub type Resize = fn(&[u8], u32) -> Result<Option<(&'static str, u32, u32, Vec<u8>)>, String>;

static RESIZE: OnceLock<Resize> = OnceLock::new();

/// Makes `image_resize` work, for the whole process.
pub fn set_resize(f: Resize) {
    let _ = RESIZE.set(f);
}

/// A clean copy with at most `largest` points on each side.
pub(crate) fn small(b: &[u8], largest: u32) -> Result<(Info, Vec<u8>), String> {
    let (info, copy) = clean(b)?;
    // one that moves would stop
    let moves = info.0 == "gif" || has(&copy, b"acTL") || has(&copy, b"ANIM");
    if moves {
        return Ok((info, copy));
    }
    let resize = RESIZE.get().ok_or("images cannot be resized here")?;
    Ok(match resize(&copy, largest)? {
        Some((kind, width, height, bytes)) => ((kind, width, height), bytes),
        None => (info, copy),
    })
}

/// Is there a part of this kind near the start of a PNG or WebP image?
fn has(b: &[u8], kind: &[u8; 4]) -> bool {
    let start = &b[..b.len().min(64 * 1024)];
    !b.starts_with(b"\xff\xd8") && start.windows(4).any(|w| w == kind)
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

fn cut() -> String {
    "the image is not complete".to_string()
}

fn unknown() -> String {
    "this is not a JPEG, PNG, GIF or WebP image".to_string()
}

/// `N` bytes at `at`.
fn bytes<const N: usize>(b: &[u8], at: usize) -> Result<[u8; N], String> {
    let end = at.checked_add(N).ok_or_else(cut)?;
    let part = b.get(at..end).ok_or_else(cut)?;
    part.try_into().map_err(|_| cut())
}

fn part(b: &[u8], at: usize, length: usize) -> Result<&[u8], String> {
    let end = at.checked_add(length).ok_or_else(cut)?;
    b.get(at..end).ok_or_else(cut)
}

/// Checks an image, and gives what it is with a copy that only has what is
/// needed to show it.
pub(crate) fn clean(b: &[u8]) -> Result<(Info, Vec<u8>), String> {
    let (info, copy) = if b.starts_with(PNG) {
        png(b)?
    } else if b.starts_with(b"\xff\xd8\xff") {
        jpeg(b)?
    } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        let width = u16::from_le_bytes(bytes(b, 6)?);
        let height = u16::from_le_bytes(bytes(b, 8)?);
        // phones do not take photos in this format
        (("gif", width.into(), height.into()), b.to_vec())
    } else if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") {
        webp(b)?
    } else {
        return Err(unknown());
    };
    if info.1 == 0 || info.2 == 0 {
        return Err("the image is empty".to_string());
    }
    Ok((info, copy))
}

fn png(b: &[u8]) -> Result<(Info, Vec<u8>), String> {
    // what shows the image, its colors, and its movement
    let needed: [&[u8]; 16] = [
        b"IHDR", b"PLTE", b"IDAT", b"IEND", b"tRNS", b"gAMA", b"cHRM", b"sRGB", b"iCCP", b"sBIT",
        b"bKGD", b"pHYs", b"cICP", b"acTL", b"fcTL", b"fdAT",
    ];
    let mut out = PNG.to_vec();
    let mut info = None;
    let mut at = PNG.len();
    loop {
        let length = u32::from_be_bytes(bytes(b, at)?) as usize;
        let kind: [u8; 4] = bytes(b, at + 4)?;
        // with the length, the kind and the checksum
        let whole = part(b, at, length.checked_add(12).ok_or_else(cut)?)?;
        if info.is_none() {
            if &kind != b"IHDR" || length != 13 {
                return Err(unknown());
            }
            let width = u32::from_be_bytes(bytes(b, at + 8)?);
            info = Some(("png", width, u32::from_be_bytes(bytes(b, at + 12)?)));
        }
        if needed.contains(&&kind[..]) {
            out.extend_from_slice(whole);
        }
        at += whole.len();
        if &kind == b"IEND" {
            return Ok((info.ok_or_else(unknown)?, out));
        }
    }
}

fn webp(b: &[u8]) -> Result<(Info, Vec<u8>), String> {
    let size = u32::from_le_bytes(bytes(b, 4)?) as usize;
    let b = part(b, 0, size.checked_add(8).ok_or_else(cut)?)?;
    let mut out = b"RIFF\0\0\0\0WEBP".to_vec();
    let mut info = None;
    let mut at = 12;
    while at < b.len() {
        let kind: [u8; 4] = bytes(b, at)?;
        let length = u32::from_le_bytes(bytes(b, at + 4)?) as usize;
        let data = part(b, at + 8, length)?;
        let found = match &kind {
            b"VP8X" => {
                let [a, c, d, e, f, g] = bytes(data, 4)?;
                Some((
                    u32::from_le_bytes([a, c, d, 0]) + 1,
                    u32::from_le_bytes([e, f, g, 0]) + 1,
                ))
            }
            b"VP8 " => {
                let width = u16::from_le_bytes(bytes(data, 6)?) & 0x3fff;
                let height = u16::from_le_bytes(bytes(data, 8)?) & 0x3fff;
                Some((width.into(), height.into()))
            }
            b"VP8L" => {
                let n = u32::from_le_bytes(bytes(data, 1)?);
                Some(((n & 0x3fff) + 1, (n >> 14 & 0x3fff) + 1))
            }
            _ => None,
        };
        if info.is_none() {
            let (width, height) = found.ok_or_else(unknown)?;
            info = Some(("webp", width, height));
        }
        if matches!(
            &kind,
            b"VP8X" | b"VP8 " | b"VP8L" | b"ALPH" | b"ANIM" | b"ANMF" | b"ICCP"
        ) {
            let start = out.len();
            out.extend_from_slice(&kind);
            out.extend_from_slice(&(length as u32).to_le_bytes());
            out.extend_from_slice(data);
            if &kind == b"VP8X" {
                // what it announces is not there any more: Exif and XMP
                out[start + 8] &= !0b1100;
            }
            if length % 2 == 1 {
                out.push(0);
            }
        }
        at += 8 + length + length % 2;
    }
    let size = u32::try_from(out.len() - 8).map_err(|_| cut())?;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    Ok((info.ok_or_else(cut)?, out))
}

/// How a phone was held: 1 to 8, from the Exif data of a photo.
fn orientation(exif: &[u8]) -> Option<u16> {
    let t = exif.strip_prefix(b"Exif\0\0")?;
    let big = match t.get(..4)? {
        b"MM\0*" => true,
        b"II*\0" => false,
        _ => return None,
    };
    let short = |at: usize| {
        let two = bytes(t, at).ok()?;
        Some(if big {
            u16::from_be_bytes(two)
        } else {
            u16::from_le_bytes(two)
        })
    };
    let four = bytes(t, 4).ok()?;
    let start = if big {
        u32::from_be_bytes(four)
    } else {
        u32::from_le_bytes(four)
    } as usize;
    for i in 0..usize::from(short(start)?) {
        let entry = start.checked_add(2 + i * 12)?;
        if short(entry)? == 0x0112 {
            return short(entry + 8).filter(|n| (1..=8).contains(n));
        }
    }
    None
}

fn jpeg(b: &[u8]) -> Result<(Info, Vec<u8>), String> {
    let mut out = b[..2].to_vec();
    let mut turned = None;
    let mut info = None;
    let mut at = 2;
    loop {
        if bytes::<1>(b, at)? != [0xff] {
            return Err(unknown());
        }
        // a marker can have several 0xff before it
        while bytes::<1>(b, at + 1)? == [0xff] {
            at += 1;
        }
        let [marker] = bytes(b, at + 1)?;
        at += 2;
        if marker == 0xd9 {
            // the end; some phones put other things after
            out.extend([0xff, marker]);
            return Ok((info.ok_or_else(unknown)?, out));
        }
        if matches!(marker, 0x01 | 0xd0..=0xd7) {
            out.extend([0xff, marker]);
            continue;
        }
        let length = usize::from(u16::from_be_bytes(bytes(b, at)?));
        let whole = part(b, at, length)?;
        let data = whole.get(2..).ok_or_else(unknown)?;
        at += length;
        let keep = match marker {
            0xe1 => {
                turned = turned.or_else(|| orientation(data));
                false
            }
            // of this kind only the profile of the colors
            0xe2 => data.starts_with(b"ICC_PROFILE\0"),
            0xe0 | 0xee => true,
            // what applications and people write
            0xe3..=0xef | 0xfe => false,
            _ => true,
        };
        // the description of the image
        if matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            let height = u16::from_be_bytes(bytes(data, 1)?);
            let width = u16::from_be_bytes(bytes(data, 3)?);
            info = info.or(Some(("jpeg", u32::from(width), u32::from(height))));
            if let Some(n) = turned.take().filter(|n| *n != 1) {
                out.extend(
                    b"\xff\xe1\x00\x22Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0",
                );
                out.extend([n as u8, 0, 0, 0, 0, 0, 0]);
            }
        }
        if keep {
            out.extend([0xff, marker]);
            out.extend_from_slice(whole);
        }
        if marker == 0xda {
            // the colors, until a marker that is not one of theirs
            let start = at;
            loop {
                match bytes::<2>(b, at)? {
                    [0xff, 0x00 | 0xd0..=0xd7] => at += 2,
                    [0xff, 0xff] => at += 1,
                    [0xff, _] => break,
                    _ => at += 1,
                }
            }
            out.extend_from_slice(&b[start..at]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(kind: &[u8], data: &[u8]) -> Vec<u8> {
        let mut c = (data.len() as u32).to_be_bytes().to_vec();
        c.extend(kind);
        c.extend(data);
        c.extend([0; 4]);
        c
    }

    fn a_jpeg() -> Vec<u8> {
        let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x02\0".to_vec();
        exif.extend(b"\x0f\x01\x02\0\x01\0\0\0A\0\0\0");
        exif.extend(b"\x12\x01\x03\0\x01\0\0\0\x06\0\0\0SECRET PLACE");
        let mut j = b"\xff\xd8\xff\xe1".to_vec();
        j.extend((exif.len() as u16 + 2).to_be_bytes());
        j.extend(exif);
        j.extend(b"\xff\xfe\0\x08SECRET");
        j.extend(b"\xff\xff\xc0\0\x0b\x08\0\x02\0\x03\x01\x01\x11\0");
        j.extend(b"\xff\xda\0\x03\0ab\xff\0c\xff\xd0d\xff\xd9SECRET");
        j
    }

    fn a_png() -> Vec<u8> {
        let mut p = PNG.to_vec();
        p.extend(chunk(b"IHDR", b"\0\0\0\x03\0\0\0\x02\x08\x02\0\0\0"));
        p.extend(chunk(b"tEXt", b"SECRET"));
        p.extend(chunk(b"IDAT", b"abc"));
        p.extend(chunk(b"IEND", b""));
        p
    }

    fn a_webp() -> Vec<u8> {
        let mut w = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x0c\0\0\0\x02\0\0\x01\0\0".to_vec();
        w.extend(b"ALPH\x03\0\0\0abc\0EXIF\x06\0\0\0SECRET");
        let size = w.len() as u32 - 8;
        w[4..8].copy_from_slice(&size.to_le_bytes());
        w
    }

    #[test]
    fn kinds_and_sizes() {
        for (image, want) in [
            (a_jpeg(), ("jpeg", 3, 2)),
            (a_png(), ("png", 3, 2)),
            (a_webp(), ("webp", 3, 2)),
            (b"GIF89a\x03\0\x02\0;".to_vec(), ("gif", 3, 2)),
        ] {
            let (info, copy) = clean(&image).unwrap();
            assert_eq!(info, want);
            let text = String::from_utf8_lossy(&copy);
            assert!(
                !text.contains("SECRET") && !text.contains("PLACE"),
                "{info:?}"
            );
            // what was cleaned is clean
            assert_eq!(clean(&copy).unwrap(), (want, copy.clone()));
        }
        let (_, copy) = clean(&a_jpeg()).unwrap();
        // the photo is still upright
        let exif = copy.windows(6).position(|w| w == b"Exif\0\0").unwrap();
        assert_eq!(orientation(&copy[exif..]), Some(6));
        assert!(copy.ends_with(b"ab\xff\0c\xff\xd0d\xff\xd9"));
    }

    #[test]
    fn others_are_refused() {
        for bad in [
            &b""[..],
            b"<script>alert(1)</script>",
            b"<svg xmlns='http://www.w3.org/2000/svg'/>",
            b"%PDF-1.7",
            b"GIF89a",
            b"GIF89a\0\0\0\0",
            b"RIFF\x04\0\0\0WEBP",
            b"\xff\xd8\xff\xd9",
        ] {
            assert!(clean(bad).is_err(), "{bad:?}");
        }
        for whole in [a_jpeg(), a_png(), a_webp()] {
            // also never a panic, whatever is missing or wrong
            for n in 0..whole.len() {
                let cut = clean(&whole[..n]);
                assert!(cut.is_err() || whole[n..].starts_with(b"SECRET") || n > whole.len() - 7);
                for b in [0, 1, 0x7f, 0xff] {
                    let mut wrong = whole.clone();
                    wrong[n] = b;
                    let _ = clean(&wrong);
                }
            }
        }
    }
}
