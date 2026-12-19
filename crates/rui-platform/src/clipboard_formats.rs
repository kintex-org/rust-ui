//! Clipboard data formats decoded in-house for Wayland: `image/png` and
//! `text/uri-list`.
//!
//! The bytes come from other applications, so every decoder checks sizes before
//! it allocates and maps malformed data to "nothing to paste".

use std::ffi::OsString;
use std::io::Cursor;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

use rui_core::scene::Image;
use rui_core::traits::{MAX_CLIPBOARD_IMAGE_BYTES, is_clipboard_image};

/// Decodes the first frame of a PNG into straight-alpha RGBA8 pixels.
pub(crate) fn decode_png(bytes: &[u8]) -> Option<Image> {
    let limits = png::Limits {
        bytes: MAX_CLIPBOARD_IMAGE_BYTES,
    };
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), limits);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let (width, height) = (reader.info().width, reader.info().height);
    let rgba_len = u64::from(width)
        .checked_mul(u64::from(height))?
        .checked_mul(4)?;
    if rgba_len == 0 || rgba_len > MAX_CLIPBOARD_IMAGE_BYTES as u64 {
        return None;
    }
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut pixels).ok()?;
    pixels.truncate(info.buffer_size());
    let data = match info.color_type {
        png::ColorType::Rgba => pixels,
        png::ColorType::Rgb => pixels
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|[red, green, blue]| [*red, *green, *blue, u8::MAX])
            .collect(),
        png::ColorType::Grayscale => pixels
            .iter()
            .flat_map(|gray| [*gray, *gray, *gray, u8::MAX])
            .collect(),
        png::ColorType::GrayscaleAlpha => pixels
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|[gray, alpha]| [*gray, *gray, *gray, *alpha])
            .collect(),
        // `normalize_to_color8` expands palettes.
        png::ColorType::Indexed => return None,
    };
    Some(Image::new(width, height, data)).filter(is_clipboard_image)
}

/// Encodes an image as PNG; malformed images yield `None`.
pub(crate) fn encode_png(image: &Image) -> Option<Vec<u8>> {
    if !is_clipboard_image(image) {
        return None;
    }
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    // The UI thread waits for the result.
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&image.data).ok()?;
    writer.finish().ok()?;
    Some(bytes)
}

/// Reads the local files of a `text/uri-list` (RFC 2483). Comments, other
/// schemes, remote hosts, and malformed entries are skipped.
pub(crate) fn parse_uri_list(bytes: &[u8]) -> Vec<PathBuf> {
    bytes
        .split(|byte| matches!(byte, b'\n' | b'\r'))
        .filter_map(file_uri_path)
        .collect()
}

fn file_uri_path(uri: &[u8]) -> Option<PathBuf> {
    let (scheme, rest) = uri.split_at_checked(b"file://".len())?;
    if !scheme.eq_ignore_ascii_case(b"file://") {
        return None;
    }
    let slash = rest.iter().position(|byte| *byte == b'/')?;
    let (host, path) = rest.split_at(slash);
    if !host.is_empty() && !host.eq_ignore_ascii_case(b"localhost") {
        return None;
    }
    let path = percent_decode(path)?;
    (!path.contains(&0)).then(|| PathBuf::from(OsString::from_vec(path)))
}

/// Decodes `%XX` escapes; a broken escape rejects the whole input.
fn percent_decode(bytes: &[u8]) -> Option<Vec<u8>> {
    let hex = |byte: u8| char::from(byte).to_digit(16);
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut rest = bytes.iter();
    while let Some(byte) = rest.next() {
        if *byte == b'%' {
            let value = hex(*rest.next()?)? * 16 + hex(*rest.next()?)?;
            decoded.push(u8::try_from(value).ok()?);
        } else {
            decoded.push(*byte);
        }
    }
    Some(decoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(
        color: png::ColorType,
        depth: png::BitDepth,
        size: (u32, u32),
        data: &[u8],
    ) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, size.0, size.1);
        encoder.set_color(color);
        encoder.set_depth(depth);
        if color == png::ColorType::Indexed {
            encoder.set_palette(vec![1, 2, 3, 4, 5, 6]);
        }
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(data).unwrap();
        writer.finish().unwrap();
        bytes
    }

    #[test]
    fn png_round_trip_keeps_straight_alpha() {
        let image = Image::new(2, 1, vec![255, 0, 0, 128, 1, 2, 3, 0]);
        assert_eq!(decode_png(&encode_png(&image).unwrap()), Some(image));
    }

    #[test]
    fn png_color_types_expand_to_rgba() {
        use png::{BitDepth, ColorType};
        let cases: [(ColorType, BitDepth, &[u8], [u8; 4]); 5] = [
            (ColorType::Rgb, BitDepth::Eight, &[7, 8, 9], [7, 8, 9, 255]),
            (ColorType::Grayscale, BitDepth::Eight, &[7], [7, 7, 7, 255]),
            (
                ColorType::GrayscaleAlpha,
                BitDepth::Eight,
                &[7, 8],
                [7, 7, 7, 8],
            ),
            (ColorType::Indexed, BitDepth::Eight, &[1], [4, 5, 6, 255]),
            (
                ColorType::Rgb,
                BitDepth::Sixteen,
                &[7, 0, 8, 0, 9, 0],
                [7, 8, 9, 255],
            ),
        ];
        for (color, depth, data, expected) in cases {
            let image = decode_png(&encode(color, depth, (1, 1), data));
            assert_eq!(
                image,
                Some(Image::new(1, 1, expected.to_vec())),
                "{color:?}"
            );
        }
    }

    #[test]
    fn broken_png_data_is_no_image() {
        let bytes = encode_png(&Image::new(8, 8, vec![200; 256])).unwrap();
        assert_eq!(decode_png(b""), None);
        assert_eq!(decode_png(b"not a png"), None);
        for end in 0..bytes.len() - 12 {
            // Only the closing IEND chunk may be missing.
            let _ = decode_png(&bytes[..end]);
        }
        assert_eq!(decode_png(&bytes[..40]), None);
        for index in 0..bytes.len() {
            let mut flipped = bytes.clone();
            flipped[index] ^= 0xFF;
            let _ = decode_png(&flipped);
        }
    }

    #[test]
    fn oversized_png_header_is_rejected_before_allocating() {
        // 60000 x 60000 RGBA would need 14 GB.
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 60_000, 60_000);
        encoder.set_color(png::ColorType::Rgba);
        drop(encoder.write_header().unwrap());
        assert_eq!(decode_png(&bytes), None);
    }

    #[test]
    fn malformed_images_are_not_encoded() {
        assert_eq!(encode_png(&Image::new(0, 0, Vec::new())), None);
        assert_eq!(encode_png(&Image::new(2, 2, vec![0; 3])), None);
    }

    #[test]
    fn uri_list_keeps_local_files_only() {
        let list = b"# copied\r\nfile:///tmp/a%20b.txt\r\nfile://localhost/tmp/%C3%BC\n\
            file://server/share\r\nhttps://example.com/x\r\nFILE:///c\r\n\
            file:///bad%2\r\nfile:///nul%00\r\nfile://\r\n";
        let paths = ["/tmp/a b.txt", "/tmp/\u{fc}", "/c"].map(PathBuf::from);
        assert_eq!(parse_uri_list(list), paths);
        assert!(parse_uri_list(b"").is_empty());
        assert!(parse_uri_list(&[0xFF; 64]).is_empty());
    }
}
