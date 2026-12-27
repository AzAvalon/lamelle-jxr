//! JPEG XR: the decoders compared, each decoding a file into a caller's buffer in the order
//! jxrlib gives (8-bit colour as B, G, R; 16-bit colour as R, G, B; gray as gray), alpha dropped.

use crate::Error;

/// Runs only where lamelle-jxr itself has its AVX-512 kernels.
pub const AVX512: &str = "lamelle-jxr@avx512";

/// The decoders of a run: id, the `LAMELLE_JXR_SIMD` cap of the child (`avx2`: none but on x86).
pub const DECODERS: [(&str, Option<&str>); 6] = [
    ("lamelle-jxr", Some("avx2")),
    (AVX512, None),
    ("lamelle-jxr@scalar", Some("scalar")),
    ("jxr", None),
    ("petunia-jpeg-xr", None),
    ("openreadout-jpegxr", None),
];

/// The size of the output of an image: one picture of 1, 1/4 or 1/16 of its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scale {
    Full,
    Quarter,
    Sixteenth,
}

impl Scale {
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "1" | "full" => Self::Full,
            "4" | "quarter" => Self::Quarter,
            "16" | "sixteenth" => Self::Sixteenth,
            _ => return None,
        })
    }

    /// The scale as a fraction, as the rows of the site name it.
    pub const fn fraction(self) -> &'static str {
        match self {
            Self::Full => "1/1",
            Self::Quarter => "1/4",
            Self::Sixteenth => "1/16",
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Full => "1",
            Self::Quarter => "1/4",
            Self::Sixteenth => "1/16",
        }
    }
}

/// A JPEG XR decoder that keeps its state from one image to the next.
pub trait Unjxr {
    /// Decodes `src` at `scale` into `out` (cleared first) as little-endian sample bytes.
    fn decode(&mut self, src: &[u8], scale: Scale, out: &mut Vec<u8>) -> Result<(), Error>;
}

/// The decoder `id`.
pub fn decoder(id: &str) -> Result<Box<dyn Unjxr>, Error> {
    Ok(match lib(id) {
        "lamelle-jxr" => Box::new(Lamelle::default()),
        "jxr" => Box::new(Jxr::default()),
        "petunia-jpeg-xr" => Box::new(Petunia),
        "openreadout-jpegxr" => Box::new(Openreadout),
        _ => return Err(format!("unknown JPEG XR decoder {id}").into()),
    })
}

/// The library of a decoder id: `<lib>` or `<lib>@<variant>`.
pub fn lib(id: &str) -> &str {
    id.split('@').next().unwrap_or(id)
}

/// Whether decoder `id` decodes reduced scales.
pub fn scales(id: &str) -> bool {
    matches!(lib(id), "lamelle-jxr" | "jxr" | "jxrlib")
}

/// The number of pixels of the picture that `src` gives at `scale`.
pub fn pixels(src: &[u8], scale: Scale) -> Result<u64, Error> {
    let options = lamelle_jxr::DecodeOptions {
        scale: match scale {
            Scale::Full => lamelle_jxr::Scale::Full,
            Scale::Quarter => lamelle_jxr::Scale::Quarter,
            Scale::Sixteenth => lamelle_jxr::Scale::Sixteenth,
        },
        ..Default::default()
    };
    let size = lamelle_jxr::Decoder::default().output_size(src, &options)?;
    Ok(u64::from(size.width) * u64::from(size.height))
}

fn le16(samples: &[u16], out: &mut Vec<u8>) {
    out.clear();
    out.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
}

/// lamelle-jxr, one reused decoder.
#[derive(Default)]
pub struct Lamelle {
    decoder: lamelle_jxr::Decoder,
    wide: Vec<u16>,
}

impl Unjxr for Lamelle {
    fn decode(&mut self, src: &[u8], scale: Scale, out: &mut Vec<u8>) -> Result<(), Error> {
        // the format `Jxr` asks for, without alpha
        let header = lamelle_jxr::read_header(src)?;
        let wide = header.sample != lamelle_jxr::SampleType::U8;
        let options = lamelle_jxr::DecodeOptions {
            format: match (header.channels, wide) {
                (1, _) => lamelle_jxr::PixelFormat::Gray,
                (_, false) => lamelle_jxr::PixelFormat::Bgr,
                (_, true) => lamelle_jxr::PixelFormat::Rgb,
            },
            scale: match scale {
                Scale::Full => lamelle_jxr::Scale::Full,
                Scale::Quarter => lamelle_jxr::Scale::Quarter,
                Scale::Sixteenth => lamelle_jxr::Scale::Sixteenth,
            },
            ..Default::default()
        };
        let size = self.decoder.output_size(src, &options)?;
        let row = size.width as usize * size.channels;
        let count = row * size.height as usize;
        if wide {
            self.wide.resize(count, 0);
            self.decoder
                .decode_into_u16(src, &options, &mut self.wide, row)?;
            le16(&self.wide, out);
        } else {
            out.resize(count, 0);
            self.decoder.decode_into(src, &options, out, row)?;
        }
        Ok(())
    }
}

/// jxr 0.6; its rayon pool is held to one thread by `RAYON_NUM_THREADS=1` (the runs set it).
#[derive(Default)]
pub struct Jxr {
    wide: Vec<u16>,
}

impl Unjxr for Jxr {
    fn decode(&mut self, src: &[u8], scale: Scale, out: &mut Vec<u8>) -> Result<(), Error> {
        let header = lamelle_jxr::read_header(src)?;
        let wide = header.sample != lamelle_jxr::SampleType::U8;
        let layout = match (header.channels, wide) {
            (1, _) => jxr::ChannelLayout::Luma,
            (_, false) => jxr::ChannelLayout::Bgr,
            (_, true) => jxr::ChannelLayout::Rgb,
        };
        let format = if wide {
            jxr::PixelFormat::U16(layout)
        } else {
            jxr::PixelFormat::U8(layout)
        };
        let request = jxr::DecodeRequest::new(format)
            .with_alpha(jxr::AlphaHandling::Drop)
            .with_scale(match scale {
                Scale::Full => jxr::DecodeScale::Full,
                Scale::Quarter => jxr::DecodeScale::Quarter,
                Scale::Sixteenth => jxr::DecodeScale::Sixteenth,
            });
        let view = jxr::JxrView::parse(src).map_err(|error| error.to_string())?;
        // into a reused buffer, as lamelle-jxr is timed
        let factor = match scale {
            Scale::Full => 1,
            Scale::Quarter => 4,
            Scale::Sixteenth => 16,
        };
        let channels = if header.channels == 1 { 1 } else { 3 };
        let count = header.width.div_ceil(factor) as usize
            * header.height.div_ceil(factor) as usize
            * channels;
        let mut decoder = view.decoder();
        if wide {
            self.wide.resize(count, 0);
            decoder
                .decode_into(&request, &mut self.wide)
                .map_err(|error| error.to_string())?;
            le16(&self.wide, out);
        } else {
            out.resize(count, 0);
            decoder
                .decode_into(&request, out.as_mut_slice())
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

/// petunia-jpeg-xr (MPL-2.0), full scale only; it gives R, G, B.
pub struct Petunia;

impl Unjxr for Petunia {
    fn decode(&mut self, src: &[u8], scale: Scale, out: &mut Vec<u8>) -> Result<(), Error> {
        if scale != Scale::Full {
            return Err("petunia-jpeg-xr: no reduced scale".into());
        }
        let header = lamelle_jxr::read_header(src)?;
        if header.sample == lamelle_jxr::SampleType::U8 {
            let tile = petunia_jpeg_xr::decode_tile_u8(src).map_err(|error| error.to_string())?;
            *out = tile.data;
            if tile.components == 3 {
                for pixel in out.as_chunks_mut::<3>().0 {
                    pixel.swap(0, 2);
                }
            }
        } else {
            let tile = petunia_jpeg_xr::decode_tile_u16(src).map_err(|error| error.to_string())?;
            *out = tile.data; // little-endian bytes already
        }
        Ok(())
    }
}

/// openreadout-jpegxr, lamelle's decoder today: `probe` then `decode`, full scale only.
pub struct Openreadout;

impl Unjxr for Openreadout {
    fn decode(&mut self, src: &[u8], scale: Scale, out: &mut Vec<u8>) -> Result<(), Error> {
        if scale != Scale::Full {
            return Err("openreadout-jpegxr: no reduced scale".into());
        }
        let info = openreadout_jpegxr::probe(src).map_err(|error| error.to_string())?;
        let size = (info.width * info.height * info.channels) as usize * info.sample.bytes();
        *out = openreadout_jpegxr::decode(src, size)
            .map_err(|error| error.to_string())?
            .data;
        Ok(())
    }
}
