//! The committed state icons (assets/tray, rendered by scripts/render-tray-icons.sh) as
//! ARGB32 pixmaps for the StatusNotifierItem.
use crate::app::model::IconState;
use std::collections::HashMap;

pub(crate) const SIZES: [u32; 6] = [16, 22, 24, 32, 48, 64];

macro_rules! state_pngs {
    ($state:literal) => {
        [
            include_bytes!(concat!("../../assets/tray/", $state, "-16.png")).as_slice(),
            include_bytes!(concat!("../../assets/tray/", $state, "-22.png")).as_slice(),
            include_bytes!(concat!("../../assets/tray/", $state, "-24.png")).as_slice(),
            include_bytes!(concat!("../../assets/tray/", $state, "-32.png")).as_slice(),
            include_bytes!(concat!("../../assets/tray/", $state, "-48.png")).as_slice(),
            include_bytes!(concat!("../../assets/tray/", $state, "-64.png")).as_slice(),
        ]
    };
}

/// Why a committed icon could not be turned into a pixmap. The text is the message the loader
/// produced before the errors were typed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum IconError {
    #[error(transparent)]
    Decode(png::DecodingError),
    #[error("icon too large")]
    TooLarge,
    #[error("unexpected icon format {color:?} {depth:?}")]
    Format {
        color: png::ColorType,
        depth: png::BitDepth,
    },
    #[error("{state} icon is {width}x{height}, expected {expected}")]
    Size {
        state: &'static str,
        width: i32,
        height: i32,
        expected: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pixmap {
    pub width: i32,
    pub height: i32,
    /// ARGB32, network byte order.
    pub data: Vec<u8>,
}

#[derive(Debug)]
pub(crate) struct Icons {
    by_state: HashMap<&'static str, Vec<Pixmap>>,
}

/// The pixmaps of `state` are square and in the order of [`SIZES`].
fn check_sizes(state: &'static str, pixmaps: &[Pixmap]) -> Result<(), IconError> {
    for (size, pixmap) in SIZES.iter().zip(pixmaps) {
        let extent = i32::try_from(*size).unwrap_or(i32::MAX);
        if (pixmap.width, pixmap.height) != (extent, extent) {
            return Err(IconError::Size {
                state,
                width: pixmap.width,
                height: pixmap.height,
                expected: *size,
            });
        }
    }
    Ok(())
}

pub(crate) fn rgba_to_argb(rgba: &[u8]) -> Vec<u8> {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, a]| [a, r, g, b])
        .collect()
}

fn decode(bytes: &[u8]) -> Result<Pixmap, IconError> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().map_err(IconError::Decode)?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or(IconError::TooLarge)?];
    let info = reader.next_frame(&mut buf).map_err(IconError::Decode)?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return Err(IconError::Format {
            color: info.color_type,
            depth: info.bit_depth,
        });
    }
    let (width, height) = pixmap_extent(info.width, info.height)?;
    Ok(Pixmap {
        width,
        height,
        data: rgba_to_argb(&buf[..info.buffer_size()]),
    })
}

/// The width and height of a decoded image as a pixmap holds them: a side beyond `i32` has none.
fn pixmap_extent(width: u32, height: u32) -> Result<(i32, i32), IconError> {
    let side = |pixels| i32::try_from(pixels).map_err(|_| IconError::TooLarge);
    Ok((side(width)?, side(height)?))
}

impl Icons {
    /// Decode every committed PNG once; the tray then only clones.
    pub(crate) fn load() -> Result<Self, IconError> {
        let sets: [(&'static str, [&[u8]; 6]); 7] = [
            ("idle", state_pngs!("idle")),
            ("loading", state_pngs!("loading")),
            ("ready", state_pngs!("ready")),
            ("sleeping", state_pngs!("sleeping")),
            ("lent", state_pngs!("lent")),
            ("error", state_pngs!("error")),
            ("gone", state_pngs!("gone")),
        ];
        let mut by_state = HashMap::new();
        for (state, pngs) in sets {
            let pixmaps = pngs
                .iter()
                .map(|png| decode(png))
                .collect::<Result<Vec<_>, _>>()?;
            check_sizes(state, &pixmaps)?;
            by_state.insert(state, pixmaps);
        }
        Ok(Self { by_state })
    }

    pub(crate) fn for_state(&self, state: IconState) -> &[Pixmap] {
        self.by_state
            .get(state.file_stem())
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::model::IconState;

    #[test]
    fn every_state_has_all_sizes_as_argb() {
        let icons = Icons::load().unwrap();
        for state in [
            IconState::Idle,
            IconState::Loading,
            IconState::Ready,
            IconState::Sleeping,
            IconState::Lent,
            IconState::Error,
            IconState::Gone,
        ] {
            let pixmaps = icons.for_state(state);
            assert_eq!(pixmaps.len(), SIZES.len(), "{state:?}");
            for (size, pixmap) in SIZES.iter().zip(pixmaps) {
                let extent = i32::try_from(*size).unwrap();
                assert_eq!((pixmap.width, pixmap.height), (extent, extent));
                assert_eq!(pixmap.data.len(), (*size * *size * 4) as usize);
            }
        }
    }

    /// The CRC-32 a PNG chunk ends with: eight shifts per byte, the polynomial mixed in where the
    /// bit shifted out was set.
    fn crc32(bytes: &[u8]) -> u32 {
        let shift = |crc: u32, _| (crc >> 1) ^ (0xEDB8_8320 & 0_u32.wrapping_sub(crc & 1));
        !bytes.iter().fold(u32::MAX, |crc, byte| {
            (0..8).fold(crc ^ u32::from(*byte), shift)
        })
    }

    fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut bytes = u32::try_from(data.len()).unwrap().to_be_bytes().to_vec();
        let body = [kind.as_slice(), data].concat();
        bytes.extend_from_slice(&body);
        bytes.extend_from_slice(&crc32(&body).to_be_bytes());
        bytes
    }

    /// A PNG that is nothing but a header declaring `width` x `height` pixels of 8-bit RGBA, and
    /// an empty image-data stream: enough for the decoder to size the image, with no pixel in it.
    fn header_only_png(width: u32, height: u32) -> Vec<u8> {
        let mut header = [width.to_be_bytes(), height.to_be_bytes()].concat();
        header.extend_from_slice(&[8, 6, 0, 0, 0]);
        [
            b"\x89PNG\r\n\x1a\n".to_vec(),
            chunk(b"IHDR", &header),
            chunk(b"IDAT", &[0x78, 0x9c, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01]),
            chunk(b"IEND", &[]),
        ]
        .concat()
    }

    #[test]
    fn the_crc_of_a_chunk_is_the_standard_one() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    /// The decoder sizes an image from its header and refuses what its limits (64 MiB of output)
    /// do not allow, before anything is allocated: a header alone, with no pixel behind it,
    /// shows that no buffer is made for 2^31 x 1 pixels or for 2^32 x 2^32 pixels.
    #[test]
    fn a_header_that_declares_an_enormous_image_is_refused_before_any_buffer_is_made() {
        for (width, height) in [(1_u32 << 31, 1), (u32::MAX, u32::MAX)] {
            let error = decode(&header_only_png(width, height)).unwrap_err();

            assert!(
                matches!(error, IconError::Decode(png::DecodingError::LimitsExceeded)),
                "{width}x{height}: {error}"
            );
        }
    }

    #[test]
    fn a_side_beyond_i32_has_no_pixmap_and_the_largest_one_has() {
        let beyond = u32::try_from(i32::MAX).unwrap() + 1;
        let widest = pixmap_extent(beyond, 1).unwrap_err();
        let tallest = pixmap_extent(1, beyond).unwrap_err();
        assert!(matches!(widest, IconError::TooLarge), "{widest}");
        assert!(matches!(tallest, IconError::TooLarge), "{tallest}");
        assert_eq!(
            pixmap_extent(beyond - 1, 64).unwrap(),
            (i32::MAX, 64),
            "the largest side that fits still does"
        );
    }

    #[test]
    fn rgba_becomes_argb_in_network_order() {
        assert_eq!(
            rgba_to_argb(&[1, 2, 3, 4, 5, 6, 7, 8]),
            vec![4, 1, 2, 3, 8, 5, 6, 7]
        );
    }
}
