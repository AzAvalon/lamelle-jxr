//! The decoder: headers, then pixels into the caller's buffer.

use crate::error::{Error, Result};
use crate::header::{Header, Parsed, SampleType, parse};
use crate::native::{
    CpuCapabilities, CpuDecodeWorkspace, decode_cpu_into_with_workspace, prepare_output_format,
    prepare_plan,
};
use crate::options::{DecodeOptions, PixelFormat, Scale};
use crate::types::{
    AlphaHandling, ChannelLayout, DecodeLimits, DecodeRequest, DecodeScale, DecodedSamplesMut,
    PreparedPlan,
};

/// A JPEG XR decoder. It keeps its working memory from one decode to the next: decoding many
/// tiles with one `Decoder` allocates little after the first. It never starts a thread: tiles
/// are independent, so a caller decodes them in parallel with one `Decoder` per thread.
///
/// The decoders of a process also share the small tables that scale the reduced resolutions of
/// files coded with overlap filtering, at most 640 KiB of them, so that a new decoder does not
/// measure them again. No decoder waits for another to read them.
#[derive(Debug, Default)]
pub struct Decoder {
    workspace: CpuDecodeWorkspace,
    /// The 8-bit picture of an 8-bit image decoded by [`Decoder::decode_into_u16`], before it
    /// is widened.
    widening: Vec<u8>,
}

/// What a decode wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decoded {
    /// Width of the decoded picture (after scale and region).
    pub width: u32,
    /// Height of the decoded picture.
    pub height: u32,
    /// Channels of each pixel.
    pub channels: usize,
}

/// The output buffer of a decode.
enum Out<'a> {
    U8(&'a mut [u8]),
    U16(&'a mut [u16]),
}

impl Decoder {
    /// A decoder with no working memory yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads the headers of `data` ([`crate::read_header`]).
    pub fn read_header(&self, data: &[u8]) -> Result<Header> {
        crate::read_header(data)
    }

    /// The size of the picture that `options` gives of `data`, and channels of each pixel.
    pub fn output_size(&self, data: &[u8], options: &DecodeOptions) -> Result<Decoded> {
        let parsed = parse(data)?;
        let (_, plan) = request_and_plan(data, &parsed, options, SampleType::U8, true)?;
        output_of(&parsed.header, &plan, options)
    }

    /// Decodes `data`, an image of 8-bit unsigned samples, into `out`: rows `stride` bytes
    /// apart, each `width * channels` bytes long ([`Self::output_size`]). The bytes between
    /// rows are left as they are.
    pub fn decode_into(
        &mut self,
        data: &[u8],
        options: &DecodeOptions,
        out: &mut [u8],
        stride: usize,
    ) -> Result<Decoded> {
        self.decode(data, options, Out::U8(out), stride)
    }

    /// [`Self::decode_into`] into `u16` samples, for an image of any bit depth. `stride` counts
    /// samples.
    ///
    /// The samples are in the image's own range, not scaled to 16 bits: a sample of `b` bits is
    /// from 0 to `2^b - 1` (1023 for 10 bits, 65535 for 16). An 8-bit image gives the samples of
    /// [`Self::decode_into`], from 0 to 255, widened to `u16`, with every region and scale
    /// that `decode_into` takes; it goes through the 8-bit decode and then a widening of each row,
    /// whose buffer the decoder keeps with its working memory. [`Header::bits_per_sample`] still
    /// tells the depth.
    pub fn decode_into_u16(
        &mut self,
        data: &[u8],
        options: &DecodeOptions,
        out: &mut [u16],
        stride: usize,
    ) -> Result<Decoded> {
        self.decode(data, options, Out::U16(out), stride)
    }

    fn decode(
        &mut self,
        data: &[u8],
        options: &DecodeOptions,
        out: Out<'_>,
        stride: usize,
    ) -> Result<Decoded> {
        let result = self.decode_with_workspace(data, options, out, stride);
        // A capacity check, nothing more, on the way out
        let cap = usize::try_from(options.limits.max_retained).unwrap_or(usize::MAX);
        if result.is_err() || self.retained_bytes() > cap {
            self.shrink();
        }
        result
    }

    fn decode_with_workspace(
        &mut self,
        data: &[u8],
        options: &DecodeOptions,
        out: Out<'_>,
        stride: usize,
    ) -> Result<Decoded> {
        let parsed = parse(data)?;
        // An 8-bit image is decoded as 8 bits, whatever the buffer, and widened to it
        let widen = matches!(out, Out::U16(_)) && parsed.header.sample == SampleType::U8;
        let sample = match out {
            Out::U16(_) if !widen => SampleType::U16,
            _ => SampleType::U8,
        };
        let (request, plan) = request_and_plan(data, &parsed, options, sample, false)?;
        let decoded = output_of(&parsed.header, &plan, options)?;
        let row = usize::try_from(decoded.width)
            .ok()
            .and_then(|width| width.checked_mul(decoded.channels))
            .ok_or(Error::Overflow)?;
        let rows = usize::try_from(decoded.height).map_err(|_| Error::Overflow)?;
        if stride < row {
            return Err(Error::InvalidBufferSize);
        }
        let need = rows
            .checked_sub(1)
            .map_or(Some(0), |last| last.checked_mul(stride)?.checked_add(row))
            .ok_or(Error::Overflow)?;
        let cpu = CpuCapabilities::detect().on_calling_thread();
        let mut widening = Vec::new();
        let mut target = None;
        let original_stride = stride;
        let mut stride = stride;
        let destination = match out {
            Out::U8(out) => {
                DecodedSamplesMut::U8(out.get_mut(..need).ok_or(Error::InvalidBufferSize)?)
            }
            Out::U16(out) if widen => {
                target = Some(out.get_mut(..need).ok_or(Error::InvalidBufferSize)?);
                widening = std::mem::take(&mut self.widening);
                widening.clear();
                widening.resize(row.checked_mul(rows).ok_or(Error::Overflow)?, 0);
                stride = row;
                DecodedSamplesMut::U8(&mut widening)
            }
            Out::U16(out) => {
                DecodedSamplesMut::U16(out.get_mut(..need).ok_or(Error::InvalidBufferSize)?)
            }
        };
        let result = decode_cpu_into_with_workspace(
            data,
            &parsed.codestream,
            &plan,
            &request,
            cpu,
            &mut self.workspace,
            destination,
            stride,
        );
        if let Some(target) = target {
            if result.is_ok() && row > 0 {
                widen_rows(&widening, target, row, original_stride);
            }
            self.widening = widening;
        }
        result?;
        Ok(decoded)
    }

    /// Frees the working memory kept from earlier decodes. The next decode allocates again.
    pub fn shrink(&mut self) {
        self.workspace.release();
        self.widening = Vec::new();
    }

    /// Bytes of working memory kept for the next decode, as of the last one: the large
    /// buffers, by capacity.
    #[must_use]
    pub fn retained_bytes(&self) -> usize {
        self.workspace
            .retained_bytes()
            .saturating_add(self.widening.capacity())
    }
}

/// Widens the rows of `bytes` (`row` long, one after the other) to `out`, rows `stride` apart.
fn widen_rows(bytes: &[u8], out: &mut [u16], row: usize, stride: usize) {
    for (from, to) in bytes.chunks_exact(row).zip(out.chunks_mut(stride)) {
        for (to, &from) in to.iter_mut().zip(from) {
            *to = u16::from(from);
        }
    }
}

/// The request of `options` for buffers of `sample`, and its plan.
fn request_and_plan(
    data: &[u8],
    parsed: &Parsed,
    options: &DecodeOptions,
    sample: SampleType,
    any_sample: bool,
) -> Result<(DecodeRequest, PreparedPlan)> {
    let header = &parsed.header;
    if header.sample == SampleType::Other {
        return Err(Error::Unsupported);
    }
    if !any_sample && header.sample != sample {
        return Err(Error::InvalidRequest);
    }
    let format = match options.format {
        PixelFormat::Native => header.format,
        other => other,
    };
    let layout = match format {
        PixelFormat::Gray | PixelFormat::Native => ChannelLayout::Luma,
        PixelFormat::GrayAlpha => ChannelLayout::LumaAlpha,
        PixelFormat::Rgb => ChannelLayout::Rgb,
        PixelFormat::Bgr => ChannelLayout::Bgr,
        PixelFormat::Rgba => ChannelLayout::Rgba,
        PixelFormat::Bgra => ChannelLayout::Bgra,
    };
    let output = match header.sample {
        SampleType::U16 => crate::types::PixelFormat::U16(layout),
        _ => crate::types::PixelFormat::U8(layout),
    };
    let alpha = if matches!(
        format,
        PixelFormat::GrayAlpha | PixelFormat::Rgba | PixelFormat::Bgra
    ) {
        AlphaHandling::Preserve
    } else {
        AlphaHandling::Drop
    };
    let scale = match options.scale {
        Scale::Full => DecodeScale::Full,
        Scale::Quarter => DecodeScale::Quarter,
        Scale::Sixteenth => DecodeScale::Sixteenth,
    };
    let memory = options.limits.max_memory;
    let limits = DecodeLimits {
        max_pixels: options.limits.max_pixels,
        max_coefficient_bytes: memory,
        max_host_allocation_bytes: memory,
        ..DecodeLimits::default()
    };
    let mut request = DecodeRequest::new(output)
        .with_alpha(alpha)
        .with_scale(scale);
    request.limits = limits;
    if let Some(region) = options.region {
        request = request.with_region(region.into());
    }
    let plan = prepare_plan(data.len(), &parsed.codestream, &request)?;
    // what the decode checks of the output, for `output_size` to refuse what it refuses
    prepare_output_format(&parsed.codestream, &plan, &request)?;
    Ok((request, plan))
}

fn output_of(header: &Header, plan: &PreparedPlan, options: &DecodeOptions) -> Result<Decoded> {
    let format = match options.format {
        PixelFormat::Native => header.format,
        other => other,
    };
    let region = plan.decoded_region;
    let (width, height) = match options.scale {
        Scale::Full => (region.w, region.h),
        _ => (region.w, region.h),
    };
    Ok(Decoded {
        width,
        height,
        channels: header.channels_of(format),
    })
}
