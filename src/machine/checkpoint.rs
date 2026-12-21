//! Bound both sides of the large-heap fallback. Use one encoder regardless of
//! which compression backends the frontend enables in its other dependencies.
use miniz_oxide::{
    DataFormat, MZFlush, MZStatus,
    deflate::{CompressionLevel, core::CompressorOxide, stream::deflate},
};
use std::io::{self, BufWriter, Write};

pub(super) const MAX_JSON: usize = 16 * 1024 * 1024;

struct Encoder<'a> {
    compressor: CompressorOxide,
    output: &'a mut [u8],
    written: usize,
    remaining: usize,
}

impl Write for Encoder<'_> {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        if input.len() > self.remaining {
            return Err(io::Error::other("guest state exceeds capacity"));
        }
        let result = deflate(
            &mut self.compressor,
            input,
            &mut self.output[self.written..],
            MZFlush::None,
        );
        if result.status.is_err() || result.bytes_consumed != input.len() {
            return Err(io::Error::other("compressed state exceeds capacity"));
        }
        self.written += result.bytes_written;
        self.remaining -= input.len();
        Ok(input.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn compress(
    state: &impl serde::Serialize,
    output: &mut [u8],
) -> Result<usize, &'static str> {
    let mut encoder = Encoder {
        compressor: CompressorOxide::with_format_and_level(
            DataFormat::Zlib,
            CompressionLevel::BestSpeed,
        ),
        output,
        written: 0,
        remaining: MAX_JSON,
    };
    // Batch the serializer's tiny writes without materializing the expanded heap.
    let mut writer = BufWriter::new(&mut encoder);
    serde_json::to_writer(&mut writer, state).map_err(|_| "guest state exceeds capacity")?;
    writer
        .into_inner()
        .map_err(|_| "compressed state exceeds capacity")?;
    let result = deflate(
        &mut encoder.compressor,
        &[],
        &mut encoder.output[encoder.written..],
        MZFlush::Finish,
    );
    if result.status != Ok(MZStatus::StreamEnd) {
        return Err("compressed state exceeds capacity");
    }
    Ok(encoder.written + result.bytes_written)
}

#[cfg(test)]
mod tests {
    #[test]
    fn incomplete_stream_is_not_a_checkpoint() {
        let mut output = [0; 64];
        let used = super::compress(&42, &mut output).unwrap();
        assert!(super::compress(&42, &mut output[..used - 1]).is_err());
    }
}
