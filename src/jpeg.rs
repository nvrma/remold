//! What a JPEG says about itself, and a copy of it without the camera,
//! location and thumbnail inside, with the picture left exactly as it is.
//! Used to put photos in a PDF without compressing them a second time.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Head {
    /// EXIF's orientation, 1 (upright) to 8.
    pub orientation: u16,
    /// It has a colour profile that isn't sRGB, such as a phone's Display P3.
    pub wide: bool,
}

/// The marker segments up to the picture data: (marker, start, end).
fn segments(b: &[u8]) -> Option<Vec<(u8, usize, usize)>> {
    if !b.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut out = Vec::new();
    let mut at = 2;
    loop {
        // Fill bytes are allowed before a marker.
        while *b.get(at)? == 0xff && *b.get(at + 1)? == 0xff {
            at += 1;
        }
        if *b.get(at)? != 0xff {
            return None;
        }
        let marker = *b.get(at + 1)?;
        let len = u16::from_be_bytes([*b.get(at + 2)?, *b.get(at + 3)?]) as usize;
        let end = at + 2 + len;
        if len < 2 || end > b.len() {
            return None;
        }
        out.push((marker, at, end));
        if marker == 0xda {
            return Some(out);
        }
        at = end;
    }
}

fn orientation(exif: &[u8]) -> Option<u16> {
    let t = exif.strip_prefix(b"Exif\0\0")?;
    let le = t.starts_with(b"II");
    let u16_at = |i: usize| {
        let b = [*t.get(i)?, *t.get(i + 1)?];
        Some(if le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    };
    let u32_at = |i: usize| {
        let b = [*t.get(i)?, *t.get(i + 1)?, *t.get(i + 2)?, *t.get(i + 3)?];
        Some(if le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    };
    let ifd = u32_at(4)? as usize;
    (0..u16_at(ifd)? as usize)
        .map(|i| ifd + 2 + i * 12)
        .find(|e| u16_at(*e) == Some(0x0112))
        .and_then(|e| u16_at(e + 8))
        .filter(|o| (1..=8).contains(o))
}

pub fn head(b: &[u8]) -> Option<Head> {
    let mut h = Head { orientation: 1, wide: false };
    for (marker, start, end) in segments(b)? {
        let body = &b[start + 4..end];
        match marker {
            0xe1 => {
                if let Some(o) = orientation(body) {
                    h.orientation = o;
                }
            }
            // The profile's name is text inside it, plain or UTF-16.
            0xe2 if body.starts_with(b"ICC_PROFILE\0\x01") => {
                let has = |w: &[u8]| body.windows(w.len()).any(|x| x == w);
                h.wide = !has(b"sRGB") && !has(b"s\0R\0G\0B");
            }
            _ => {}
        }
    }
    Some(h)
}

/// The same picture without its metadata. The colour profile and Adobe's
/// note on how the colours are stored stay: the picture needs them.
pub fn strip(b: &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![0xff, 0xd8];
    for (marker, start, end) in segments(b)? {
        if marker == 0xda {
            out.extend_from_slice(&b[start..]);
            return Some(out);
        }
        let body = &b[start + 4..end];
        let keep = match marker {
            0xe0 => body.starts_with(b"JFIF\0"),
            0xe2 => body.starts_with(b"ICC_PROFILE\0"),
            0xee => body.starts_with(b"Adobe"),
            0xe1..=0xef | 0xfe => false,
            _ => true,
        };
        if keep {
            out.extend_from_slice(&b[start..end]);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(marker: u8, body: &[u8]) -> Vec<u8> {
        [&[0xff, marker][..], &((body.len() + 2) as u16).to_be_bytes(), body].concat()
    }

    fn photo(extra: &[Vec<u8>]) -> Vec<u8> {
        let mut b = vec![0xff, 0xd8];
        b.extend(segment(0xe0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0"));
        b.extend(extra.concat());
        b.extend(segment(0xdb, &[0; 65]));
        b.extend(segment(0xda, &[0; 10]));
        b.extend(b"picture\xff\xd9");
        b
    }

    fn exif(o: u8) -> Vec<u8> {
        // Little-endian, one entry: the orientation. Then a place.
        let t = [b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".as_slice(), &[o, 0, 0, 0], b"12.97N 77.59E"];
        segment(0xe1, &t.concat())
    }

    #[test]
    fn a_sideways_photo_is_noticed() {
        assert_eq!(head(&photo(&[])), Some(Head { orientation: 1, wide: false }));
        assert_eq!(head(&photo(&[exif(6)])).unwrap().orientation, 6);
        assert_eq!(head(&photo(&[exif(99)])).unwrap().orientation, 1, "nonsense is upright");
        assert_eq!(head(b"\x89PNG"), None);
        assert_eq!(head(&photo(&[])[..30]), None, "cut short");
    }

    #[test]
    fn a_wide_colour_profile_is_noticed() {
        let icc = |name: &[u8]| segment(0xe2, &[b"ICC_PROFILE\0\x01\x01........desc", name].concat());
        assert!(head(&photo(&[icc(b"\0D\0i\0s\0p\0l\0a\0y\0 \0P\x003")])).unwrap().wide);
        assert!(!head(&photo(&[icc(b"sRGB IEC61966-2.1")])).unwrap().wide);
        assert!(!head(&photo(&[icc(b"\0s\0R\0G\0B")])).unwrap().wide);
    }

    #[test]
    fn stripping_leaves_the_picture_and_no_place() {
        let icc = segment(0xe2, b"ICC_PROFILE\0\x01\x01sRGB");
        let b = photo(&[exif(6), icc.clone(), segment(0xfe, b"a comment")]);
        assert_eq!(strip(&b).unwrap(), photo(&[icc]));
    }
}
