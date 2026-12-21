//! Writes a PNG in bands, each packed on its own thread, so that a tall picture takes a fraction
//! of the time it would in one go.
//!
//! A PNG holds one long deflate stream. Every band is a stretch of it that ends on a whole byte
//! and leans on nothing before it, so the bands can be packed in any order and laid end to end.

use flate2::{Compress, Compression, Crc, FlushCompress};

/// A stretch of a picture's rows, packed.
pub struct Band {
    /// The whole `IDAT` chunk.
    chunk: Vec<u8>,
    /// The checksum of the rows before they were packed, and how many bytes they came to.
    sum: u32,
    length: usize,
}

const ADLER: u32 = 65521;

/// The checksum the stream ends with.
fn adler(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    // As many as can be added up before either might run over.
    for some in bytes.chunks(5552) {
        for byte in some {
            a += u32::from(*byte);
            b += a;
        }
        a %= ADLER;
        b %= ADLER;
    }
    b << 16 | a
}

/// The checksum of two stretches in a row, from each one's own and the second one's length.
fn adler_of_both(first: u32, second: u32, length: usize) -> u32 {
    let (a1, b1, a2, b2) = (first & 0xffff, first >> 16, second & 0xffff, second >> 16);
    let length = (length % ADLER as usize) as u64;
    let a = (a1 + a2 + ADLER - 1) % ADLER;
    let b = (u64::from(b1) + u64::from(b2) + length * u64::from(a1 + ADLER - 1)) % u64::from(ADLER);
    (b as u32) << 16 | a
}

fn chunk(name: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let mut made = Vec::with_capacity(content.len() + 12);
    made.extend((content.len() as u32).to_be_bytes());
    made.extend(name);
    made.extend(content);
    let mut crc = Crc::new();
    crc.update(&made[4..]);
    made.extend(crc.sum().to_be_bytes());
    made
}

/// Packs rows of blue, green, red and alpha. The alpha is left out: a page has none.
fn band(rows: &[u8], width: usize) -> Band {
    let line = width * 3 + 1;
    let mut plain = Vec::with_capacity(rows.len() / (width * 4) * line);
    let mut above = vec![0u8; width * 3];
    let mut this = vec![0u8; width * 3];
    for (nth, row) in rows.chunks_exact(width * 4).enumerate() {
        for (to, from) in this.chunks_exact_mut(3).zip(row.chunks_exact(4)) {
            to.copy_from_slice(&[from[2], from[1], from[0]]);
        }
        // Each row is written as what changed, from the row above or from the pixel to the left,
        // whichever changed less. The first has to go by the left: the one above is in another band.
        let size = |change: u8| u32::from(change.min(change.wrapping_neg()));
        let up: u32 = this.iter().zip(&above).map(|(now, was)| size(now.wrapping_sub(*was))).sum();
        let left: u32 = this[3..].iter().zip(&this).map(|(now, was)| size(now.wrapping_sub(*was))).sum();
        if nth > 0 && up <= left {
            plain.push(2);
            plain.extend(this.iter().zip(&above).map(|(now, was)| now.wrapping_sub(*was)));
        } else {
            plain.push(1);
            plain.extend(&this[..3]);
            plain.extend(this[3..].iter().zip(&this).map(|(now, was)| now.wrapping_sub(*was)));
        }
        std::mem::swap(&mut above, &mut this);
    }
    let mut packer = Compress::new(Compression::new(2), false);
    let mut packed = Vec::with_capacity(plain.len() / 4 + 1024);
    loop {
        let done = packer.total_in() as usize;
        // Never fails: there's no dictionary to be missing, and room is made below.
        let _ = packer.compress_vec(&plain[done..], &mut packed, FlushCompress::Sync);
        // With room to spare, everything has been written out.
        if packer.total_in() as usize == plain.len() && packed.len() < packed.capacity() {
            break;
        }
        packed.reserve(packed.capacity().max(1024));
    }
    Band { chunk: chunk(b"IDAT", &packed), sum: adler(&plain), length: plain.len() }
}

/// Packs a piece of a picture, given as rows of blue, green, red and alpha, on as many threads
/// as are worth it.
pub fn pack(pixels: &[u8], width: u32) -> Vec<Band> {
    let width = width as usize;
    let threads = std::thread::available_parallelism().map_or(4, usize::from).clamp(1, 8);
    let rows = (pixels.len() / (width * 4)).div_ceil(threads).max(64);
    std::thread::scope(|scope| {
        let working: Vec<_> = pixels.chunks(rows * width * 4).map(|some| scope.spawn(move || band(some, width))).collect();
        working.into_iter().filter_map(|each| each.join().ok()).collect()
    })
}

/// The bands of a whole picture, top to bottom, as a PNG.
pub fn whole(bands: &[Band], width: u32, height: u32) -> Vec<u8> {
    let mut picture = Vec::with_capacity(bands.iter().map(|band| band.chunk.len()).sum::<usize>() + 128);
    picture.extend(b"\x89PNG\r\n\x1a\n");
    let mut head = Vec::new();
    head.extend(width.to_be_bytes());
    head.extend(height.to_be_bytes());
    // Eight bits a colour, red, green and blue, and nothing out of the ordinary.
    head.extend([8, 2, 0, 0, 0]);
    picture.extend(chunk(b"IHDR", &head));
    // How the stream opens, and below how it closes: an empty last block, and the checksum.
    picture.extend(chunk(b"IDAT", &[0x78, 0x01]));
    let mut sum = 1;
    for band in bands {
        picture.extend(&band.chunk);
        sum = adler_of_both(sum, band.sum, band.length);
    }
    let mut tail = vec![0x03, 0x00];
    tail.extend(sum.to_be_bytes());
    picture.extend(chunk(b"IDAT", &tail));
    picture.extend(chunk(b"IEND", &[]));
    picture
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands_make_one_picture() {
        let (width, height) = (37usize, 300usize);
        let mut seed = 7u32;
        let pixels: Vec<u8> = (0..width * height * 4)
            .map(|at| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                if at / (width * 4) % 40 < 20 { (at / 9) as u8 } else { (seed >> 24) as u8 }
            })
            .collect();
        let half = width * 4 * 170;
        let mut bands = pack(&pixels[..half], width as u32);
        bands.extend(pack(&pixels[half..], width as u32));
        assert!(bands.len() > 2);
        let picture = whole(&bands, width as u32, height as u32);

        let (mut at, mut stream) = (8, Vec::new());
        while at < picture.len() {
            let length = u32::from_be_bytes(picture[at..at + 4].try_into().unwrap()) as usize;
            if &picture[at + 4..at + 8] == b"IDAT" {
                stream.extend(&picture[at + 8..at + 8 + length]);
            }
            at += length + 12;
        }
        let mut plain = Vec::with_capacity((width * 3 + 1) * height + 1);
        // Checks the checksum too.
        let end = flate2::Decompress::new(true).decompress_vec(&stream, &mut plain, flate2::FlushDecompress::Finish).unwrap();
        assert_eq!(end, flate2::Status::StreamEnd);
        let mut above = vec![0u8; width * 3];
        for (row, was) in plain.chunks_exact(width * 3 + 1).zip(pixels.chunks_exact(width * 4)) {
            let mut this = row[1..].to_vec();
            for at in 0..this.len() {
                let from = if row[0] == 2 { above[at] } else if at >= 3 { this[at - 3] } else { 0 };
                this[at] = this[at].wrapping_add(from);
            }
            let wanted: Vec<u8> = was.chunks_exact(4).flat_map(|each| [each[2], each[1], each[0]]).collect();
            assert_eq!(this, wanted);
            above = this;
        }
        assert_eq!(plain.len(), (width * 3 + 1) * height);
    }
}
