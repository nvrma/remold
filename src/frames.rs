//! How many pictures an image file holds: the frames of an animated GIF or
//! WebP, or the pages of a scanned TIFF. Read from the file itself, so an
//! animation is never turned into a still without saying so.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// Frames or pages, or None when the file can't be read that way.
pub fn count(path: &Path, format: &str) -> Option<u32> {
    let mut f = BufReader::new(File::open(path).ok()?);
    let n = match format {
        "gif" => gif(&mut f),
        "webp" => webp(&mut f),
        "tiff" => tiff(&mut f),
        _ => return None,
    };
    n.filter(|n| *n > 0)
}

fn bytes<const N: usize>(f: &mut impl Read) -> Option<[u8; N]> {
    let mut b = [0u8; N];
    f.read_exact(&mut b).ok().map(|_| b)
}

/// Every image descriptor is a frame. A file cut short counts what's there.
fn gif(f: &mut (impl Read + Seek)) -> Option<u32> {
    fn skip_blocks(f: &mut (impl Read + Seek)) -> Option<()> {
        loop {
            match bytes::<1>(f)?[0] {
                0 => return Some(()),
                n => f.seek_relative(n as i64).ok()?,
            };
        }
    }
    fn colours(flags: u8) -> i64 {
        if flags & 0x80 != 0 { 3 << ((flags & 7) + 1) } else { 0 }
    }
    let head = bytes::<13>(f)?;
    if !head.starts_with(b"GIF8") {
        return None;
    }
    f.seek_relative(colours(head[10])).ok()?;
    let mut n = 0;
    while let Some([kind]) = bytes::<1>(f) {
        let read = match kind {
            0x2c => bytes::<9>(f).and_then(|d| {
                n += 1;
                // The local colours and the LZW code size, then the data.
                f.seek_relative(colours(d[8]) + 1).ok()?;
                skip_blocks(f)
            }),
            0x21 => bytes::<1>(f).and_then(|_| skip_blocks(f)),
            _ => None,
        };
        if read.is_none() {
            break;
        }
    }
    Some(n)
}

/// An animated WebP has one ANMF chunk for each frame.
fn webp(f: &mut (impl Read + Seek)) -> Option<u32> {
    let head = bytes::<12>(f)?;
    if !head.starts_with(b"RIFF") || &head[8..] != b"WEBP" {
        return None;
    }
    let mut n = 0;
    while let Some(c) = bytes::<8>(f) {
        if &c[..4] == b"ANMF" {
            n += 1;
        }
        let size = u32::from_le_bytes([c[4], c[5], c[6], c[7]]) as i64;
        if f.seek_relative(size + (size & 1)).is_err() {
            break;
        }
    }
    Some(n.max(1))
}

/// Each page of a TIFF is a directory that points at the next one.
fn tiff(f: &mut (impl Read + Seek)) -> Option<u32> {
    let head = bytes::<8>(f)?;
    let le = match &head[..4] {
        b"II*\0" => true,
        b"MM\0*" => false,
        // BigTIFF is for images over 4 GB: left to the engine.
        _ => return None,
    };
    let u32_at = |b: [u8; 4]| if le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) };
    let u16_at = |b: [u8; 2]| if le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) };
    let mut at = u32_at([head[4], head[5], head[6], head[7]]);
    let mut n = 0;
    // A page list that loops back on itself has to end somewhere.
    while at != 0 && n < 10_000 {
        f.seek(SeekFrom::Start(at as u64)).ok()?;
        let Some(entries) = bytes::<2>(f) else { break };
        n += 1;
        f.seek_relative(u16_at(entries) as i64 * 12).ok()?;
        let Some(next) = bytes::<4>(f) else { break };
        at = u32_at(next);
    }
    Some(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn gif_frames_are_counted() {
        // 1×1, two colours, then `n` frames with a delay each.
        let make = |n: usize| {
            let mut g = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff".to_vec();
            for _ in 0..n {
                g.extend(b"\x21\xf9\x04\0\x0a\0\0\0");
                g.extend(b"\x2c\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0");
            }
            g.push(0x3b);
            g
        };
        assert_eq!(gif(&mut Cursor::new(make(1))), Some(1));
        assert_eq!(gif(&mut Cursor::new(make(12))), Some(12));
        let cut = make(3);
        assert_eq!(gif(&mut Cursor::new(&cut[..cut.len() - 4])), Some(3), "a file cut short");
        assert_eq!(gif(&mut Cursor::new(b"not a gif at all".to_vec())), None);
    }

    #[test]
    fn webp_frames_and_tiff_pages_are_counted() {
        let chunk = |id: &[u8], n: u32| [id, &n.to_le_bytes(), &vec![0u8; (n + (n & 1)) as usize]].concat();
        let still = [b"RIFF\0\0\0\0WEBP".to_vec(), chunk(b"VP8 ", 7)].concat();
        assert_eq!(webp(&mut Cursor::new(still)), Some(1));
        let moving =
            [b"RIFF\0\0\0\0WEBP".to_vec(), chunk(b"VP8X", 10), chunk(b"ANMF", 17), chunk(b"ANMF", 20)].concat();
        assert_eq!(webp(&mut Cursor::new(moving)), Some(2));

        // Two pages of no entries, the second right after the first.
        let two = b"II*\0\x08\0\0\0\0\0\x0e\0\0\0\0\0\0\0\0\0".to_vec();
        assert_eq!(tiff(&mut Cursor::new(two)), Some(2));
        let looping = b"MM\0*\0\0\0\x08\0\0\0\0\0\x08".to_vec();
        assert_eq!(tiff(&mut Cursor::new(looping)), Some(10_000), "a loop still ends");
    }
}
