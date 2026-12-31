//! Уменьшает снимок окна: большая картинка стоит дороже, а разобрать на ней можно столько же.

use base64::{Engine, engine::general_purpose::STANDARD};
use miniz_oxide::{deflate::compress_to_vec_zlib, inflate::decompress_to_vec_zlib_with_limit};

/// Длинная сторона снимка для модели.
const SIDE: usize = 1280;
const BYTES: usize = 256 * 1024 * 1024;

pub(crate) struct Picture {
    /// PNG в base64.
    pub(crate) data: String,
    /// Во сколько раз снимок меньше окна: по нему точка на снимке становится точкой в окне.
    pub(crate) shrink: f64,
}

/// Непонятный формат отдаём как есть.
pub(crate) fn fit(data: String) -> Picture {
    let small = STANDARD.decode(&data).ok().and_then(|bytes| shrink(&bytes, SIDE));
    match small {
        Some((bytes, shrink)) => Picture { data: STANDARD.encode(bytes), shrink },
        None => Picture { data, shrink: 1.0 },
    }
}

fn shrink(png: &[u8], side: usize) -> Option<(Vec<u8>, f64)> {
    let rest = png.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    let (mut width, mut height, mut channels, mut packed, mut at) = (0usize, 0usize, 0usize, Vec::new(), 0usize);
    while at + 8 <= rest.len() {
        let size = u32::from_be_bytes(rest[at..at + 4].try_into().ok()?) as usize;
        let body = rest.get(at + 8..at + 8 + size)?;
        match &rest[at + 4..at + 8] {
            b"IHDR" => {
                width = u32::from_be_bytes(body.get(..4)?.try_into().ok()?) as usize;
                height = u32::from_be_bytes(body.get(4..8)?.try_into().ok()?) as usize;
                // Только обычные снимки: 8 бит на цвет, без чересстрочности.
                if body.get(8) != Some(&8) || body.get(12) != Some(&0) { return None; }
                channels = match body.get(9)? { 2 => 3, 6 => 4, _ => return None };
            }
            b"IDAT" => packed.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        at += size + 12;
    }
    let scale = width.max(height) as f64 / side as f64;
    if scale <= 1.0 || width.checked_mul(height)?.checked_mul(channels)? > BYTES { return None; }
    let pixels = unfilter(decompress_to_vec_zlib_with_limit(&packed, BYTES + height).ok()?, width, height, channels)?;
    let (new_width, new_height) = (((width as f64 / scale) as usize).max(1), ((height as f64 / scale) as usize).max(1));
    let mut out = Vec::with_capacity((new_width * 3 + 1) * new_height);
    for y in 0..new_height {
        out.push(0);
        let rows = (y * height / new_height)..((y + 1) * height / new_height).max(y * height / new_height + 1);
        for x in 0..new_width {
            let columns = (x * width / new_width)..((x + 1) * width / new_width).max(x * width / new_width + 1);
            let mut sum = [0u32; 3];
            let mut count = 0;
            for row in rows.clone() {
                for column in columns.clone() {
                    let pixel = (row * width + column) * channels;
                    for (total, value) in sum.iter_mut().zip(&pixels[pixel..pixel + 3]) { *total += u32::from(*value); }
                    count += 1;
                }
            }
            out.extend(sum.map(|total| (total / count) as u8));
        }
    }
    Some((encode(&out, new_width, new_height), scale))
}

fn unfilter(raw: Vec<u8>, width: usize, height: usize, channels: usize) -> Option<Vec<u8>> {
    let stride = width * channels;
    if raw.len() < (stride + 1) * height { return None; }
    let mut out = vec![0u8; stride * height];
    for y in 0..height {
        let line = &raw[y * (stride + 1)..(y + 1) * (stride + 1)];
        let (done, rest) = out.split_at_mut(y * stride);
        let above = y.checked_sub(1).map(|y| &done[y * stride..]);
        let row = &mut rest[..stride];
        for i in 0..stride {
            let left = if i >= channels { row[i - channels] } else { 0 };
            let up = above.map_or(0, |above| above[i]);
            let corner = if i >= channels { above.map_or(0, |above| above[i - channels]) } else { 0 };
            let guess = match line[0] {
                0 => 0,
                1 => left,
                2 => up,
                3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
                4 => paeth(left, up, corner),
                _ => return None,
            };
            row[i] = line[i + 1].wrapping_add(guess);
        }
    }
    Some(out)
}

fn paeth(left: u8, up: u8, corner: u8) -> u8 {
    let guess = i16::from(left) + i16::from(up) - i16::from(corner);
    let far = |value: u8| (guess - i16::from(value)).abs();
    if far(left) <= far(up) && far(left) <= far(corner) { left } else if far(up) <= far(corner) { up } else { corner }
}

fn encode(rows: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |name: &[u8; 4], body: &[u8]| {
        png.extend((body.len() as u32).to_be_bytes());
        let from = png.len();
        png.extend(name);
        png.extend(body);
        let sum = crc(&png[from..]);
        png.extend(sum.to_be_bytes());
    };
    let mut head = [(width as u32).to_be_bytes(), (height as u32).to_be_bytes()].concat();
    head.extend([8, 2, 0, 0, 0]);
    chunk(b"IHDR", &head);
    chunk(b"IDAT", &compress_to_vec_zlib(rows, 6));
    chunk(b"IEND", &[]);
    png
}

fn crc(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |mut sum, byte| {
        sum ^= u32::from(*byte);
        for _ in 0..8 { sum = if sum & 1 == 1 { (sum >> 1) ^ 0xEDB8_8320 } else { sum >> 1 }; }
        sum
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_picture_shrinks_and_stays_a_valid_png() {
        // Левая половина красная, правая синяя.
        let (width, height) = (400usize, 200usize);
        let rows: Vec<u8> = (0..height).flat_map(|_| std::iter::once(0).chain((0..width).flat_map(|x| if x < 200 { [250, 0, 0] } else { [0, 0, 250] }))).collect();
        let png = encode(&rows, width, height);
        assert!(shrink(&png, 400).is_none(), "маленький снимок не трогаем");
        let (small, scale) = shrink(&png, 100).unwrap();
        assert_eq!(scale, 4.0);
        assert_eq!(&small[16..24], &[0, 0, 0, 100, 0, 0, 0, 50]);
        // Уменьшенный читается тем же разбором: цвета на месте.
        let packed = &small[8 + 25 + 8..small.len() - 12 - 4];
        let pixels = unfilter(decompress_to_vec_zlib_with_limit(packed, 1 << 20).unwrap(), 100, 50, 3).unwrap();
        assert_eq!((&pixels[..3], &pixels[297..300]), ([250, 0, 0].as_slice(), [0, 0, 250].as_slice()));
        assert_eq!(fit("не картинка".into()).shrink, 1.0);
    }

    #[test]
    fn crc_matches_the_png_standard() {
        assert_eq!(crc(b"IEND"), 0xAE42_6082);
    }
}
