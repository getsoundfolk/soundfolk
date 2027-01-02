// SPDX-License-Identifier: MPL-2.0
//! AAC decoding, HE-AAC (AAC+) included.
//!
//! Symphonia only decodes the AAC-LC core of an HE-AAC stream: half the sample rate, no treble.
//! [`AacDecoder`] gives its AAC packets to `rusty_aac`, which rebuilds the whole sound. The other
//! formats keep symphonia's decoders.

use std::sync::LazyLock;

use rusty_aac::{AudioSpecificConfig, Error as AacError};
use symphonia::core::audio::{
    AsGenericAudioBufferRef, Audio, AudioBuffer, AudioMut, AudioSpec, Channels,
    GenericAudioBufferRef,
};
use symphonia::core::codecs::audio::well_known::CODEC_ID_AAC;
use symphonia::core::codecs::audio::{
    AudioCodecParameters, AudioDecoder, AudioDecoderOptions, FinalizeResult,
};
use symphonia::core::codecs::registry::{
    CodecRegistry, RegisterableAudioDecoder, SupportedAudioCodec,
};
use symphonia::core::codecs::CodecInfo;
use symphonia::core::common::Tier;
use symphonia::core::errors::{decode_error, unsupported_error, Error, Result};
use symphonia::core::packet::PacketRef;

/// Object type of AAC-LC, the core of every AAC stream without a configuration (ADTS).
const AAC_LC: u8 = 2;
/// Samples per channel of an HE-AAC packet, the longest.
const MAX_FRAMES: usize = 2048;
/// Loudest sample let through. Music overshoots 1.0 a little; a damaged packet can decode to
/// thousands.
const MAX_SAMPLE: f32 = 2.0;

/// The decoders streams are played with.
pub(super) fn codecs() -> &'static CodecRegistry {
    static CODECS: LazyLock<CodecRegistry> = LazyLock::new(|| {
        let mut codecs = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut codecs);
        codecs.register_audio_decoder_at_tier::<AacDecoder>(Tier::Preferred);
        codecs
    });
    &CODECS
}

struct AacDecoder {
    decoder: rusty_aac::AacDecoder,
    params: AudioCodecParameters,
    buffer: AudioBuffer<f32>,
}

impl AacDecoder {
    fn try_new(params: &AudioCodecParameters) -> Result<Self> {
        Ok(Self {
            decoder: new_decoder(params)?,
            params: params.clone(),
            buffer: AudioBuffer::new(
                AudioSpec::new(params.sample_rate.unwrap_or(44_100), Channels::Discrete(2)),
                MAX_FRAMES,
            ),
        })
    }

    fn decode_packet(&mut self, data: &[u8]) -> Result<()> {
        let mut audio = self.decoder.decode(data, None).map_err(to_symphonia)?;
        if !(1..=2).contains(&audio.channels) {
            return unsupported_error("aac: more than two channels");
        }
        // The decoder mixes each packet with the previous ones: an invalid sample would spread to
        // the next packets, so start afresh.
        if audio.samples.iter().any(|s| !s.is_finite()) {
            self.decoder = new_decoder(&self.params)?;
            return decode_error("aac: invalid samples");
        }
        for sample in &mut audio.samples {
            *sample = sample.clamp(-MAX_SAMPLE, MAX_SAMPLE);
        }
        let spec = AudioSpec::new(audio.sample_rate, Channels::Discrete(audio.channels));
        let frames = audio.frames();
        if *self.buffer.spec() != spec || self.buffer.capacity() < frames {
            self.buffer = AudioBuffer::new(spec, frames.max(MAX_FRAMES));
        }
        self.buffer.render_uninit(Some(frames));
        self.buffer.copy_from_slice_interleaved(&audio.samples);
        Ok(())
    }
}

fn new_decoder(params: &AudioCodecParameters) -> Result<rusty_aac::AacDecoder> {
    // MP4 files carry a configuration; an ADTS stream only has its rate and channels, and
    // HE-AAC is then discovered in the packets.
    if let Some(config) = &params.extra_data {
        return rusty_aac::AacDecoder::with_config_bytes(config).map_err(to_symphonia);
    }
    let (Some(sample_rate), Some(channels)) = (params.sample_rate, &params.channels) else {
        return unsupported_error("aac: sample rate and channels are required");
    };
    let channels = match channels.count() {
        1 => 1,
        2 => 2,
        _ => return unsupported_error("aac: more than two channels"),
    };
    Ok(rusty_aac::AacDecoder::with_config(AudioSpecificConfig {
        object_type: AAC_LC,
        sample_rate,
        channels,
    }))
}

fn to_symphonia(error: AacError) -> Error {
    tracing::trace!("AAC packet not decoded: {error}");
    match error {
        AacError::Unsupported(_) | AacError::Unimplemented(_) => {
            Error::Unsupported("aac: unsupported stream")
        }
        _ => Error::DecodeError("aac: invalid packet"),
    }
}

impl AudioDecoder for AacDecoder {
    fn reset(&mut self) {
        match new_decoder(&self.params) {
            Ok(decoder) => self.decoder = decoder,
            Err(e) => tracing::warn!("AAC decoder not reset: {e}"),
        }
    }

    fn codec_info(&self) -> &CodecInfo {
        &Self::supported_codecs()[0].info
    }

    fn codec_params(&self) -> &AudioCodecParameters {
        &self.params
    }

    fn decode_ref(&mut self, packet: &PacketRef<'_>) -> Result<GenericAudioBufferRef<'_>> {
        self.buffer.clear();
        self.decode_packet(packet.data)?;
        Ok(self.buffer.as_generic_audio_buffer_ref())
    }

    fn finalize(&mut self) -> FinalizeResult {
        FinalizeResult::default()
    }

    fn last_decoded(&self) -> GenericAudioBufferRef<'_> {
        self.buffer.as_generic_audio_buffer_ref()
    }
}

impl RegisterableAudioDecoder for AacDecoder {
    fn try_registry_new(
        params: &AudioCodecParameters,
        _: &AudioDecoderOptions,
    ) -> Result<Box<dyn AudioDecoder>> {
        Ok(Box::new(Self::try_new(params)?))
    }

    fn supported_codecs() -> &'static [SupportedAudioCodec] {
        &[SupportedAudioCodec {
            id: CODEC_ID_AAC,
            info: CodecInfo {
                short_name: "aac",
                long_name: "Advanced Audio Coding",
                profiles: &[],
            },
        }]
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::{MediaSourceStream, ReadOnlySource};
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::packet::Packet;

    use super::*;

    // One second of white noise and a 440 Hz tone at 44.1 kHz stereo, encoded for these tests.
    const LC: &[u8] = include_bytes!("../../../testdata/noise-lc.aac");
    const HE: &[u8] = include_bytes!("../../../testdata/noise-he.aac");
    const HE_V2: &[u8] = include_bytes!("../../../testdata/noise-he-v2.aac");

    #[derive(Default)]
    struct Heard {
        /// Every (rate, channels) the decoder announced, without repeats in a row.
        formats: Vec<(u32, usize)>,
        samples: Vec<f32>,
        errors: usize,
    }

    /// Parameters and packets of an ADTS stream, as the engine reads them.
    fn demux(stream: &[u8]) -> (AudioCodecParameters, Vec<Packet>) {
        let source = ReadOnlySource::new(Cursor::new(stream.to_vec()));
        let mut hint = Hint::new();
        hint.mime_type("audio/aac");
        let mut format = symphonia::default::get_probe()
            .probe(
                &hint,
                MediaSourceStream::new(Box::new(source), Default::default()),
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .unwrap();
        let params = format
            .default_track(TrackType::Audio)
            .and_then(|t| t.codec_params.as_ref()?.audio())
            .unwrap()
            .clone();
        let packets = std::iter::from_fn(|| format.next_packet().ok().flatten()).collect();
        (params, packets)
    }

    fn decoder(params: &AudioCodecParameters) -> Result<Box<dyn AudioDecoder>> {
        codecs().make_audio_decoder(params, &AudioDecoderOptions::default())
    }

    fn listen(params: &AudioCodecParameters, packets: &[Packet]) -> Heard {
        let mut decoder = decoder(params).unwrap();
        let mut heard = Heard::default();
        let mut samples = Vec::new();
        for packet in packets {
            match decoder.decode(packet) {
                Ok(audio) => {
                    let format = (audio.spec().rate(), audio.spec().channels().count());
                    if heard.formats.last() != Some(&format) {
                        heard.formats.push(format);
                    }
                    audio.copy_to_vec_interleaved(&mut samples);
                    heard.samples.extend_from_slice(&samples);
                }
                Err(_) => heard.errors += 1,
            }
        }
        heard
    }

    /// Share of the left channel's energy around `hz` (Goertzel, averaged over short blocks).
    fn level(heard: &Heard, hz: f32) -> f32 {
        let (rate, channels) = heard.formats[0];
        let left: Vec<f32> = heard.samples.iter().step_by(channels).copied().collect();
        let coefficient = 2.0 * (std::f32::consts::TAU * hz / rate as f32).cos();
        let (blocks, _) = left.as_chunks::<64>();
        let count = blocks.len() as f32;
        blocks
            .iter()
            .map(|block| {
                let (mut s1, mut s2) = (0.0f32, 0.0f32);
                for &x in block {
                    (s1, s2) = (x + coefficient * s1 - s2, s1);
                }
                s1 * s1 + s2 * s2 - coefficient * s1 * s2
            })
            .sum::<f32>()
            / count
    }

    #[test]
    fn he_aac_plays_at_its_full_rate_with_its_treble() {
        for stream in [HE, HE_V2] {
            let (params, packets) = demux(stream);
            let heard = listen(&params, &packets);
            assert_eq!(heard.errors, 0);
            assert_eq!(heard.formats, [(44_100, 2)]);
            // Above 11 kHz, out of reach of the half-rate core of the stream.
            let ratio = level(&heard, 13_000.0) / level(&heard, 5_000.0);
            assert!(ratio > 0.1, "treble lost: {ratio}");
        }
    }

    #[test]
    fn plain_aac_still_plays() {
        let (params, packets) = demux(LC);
        let heard = listen(&params, &packets);
        assert_eq!(
            (heard.formats.as_slice(), heard.errors),
            (&[(44_100, 2)][..], 0)
        );
        assert!(level(&heard, 5_000.0) > 0.0);
    }

    #[test]
    fn he_aac_announced_by_its_container_plays() {
        // The configuration an MP4 file carries: HE-AAC, 22.05 kHz core, 44.1 kHz output, stereo.
        let (mut params, packets) = demux(HE);
        params.with_extra_data(Box::new([0x2b, 0x92, 0x08, 0x00]));
        let heard = listen(&params, &packets);
        assert_eq!(
            (heard.formats.as_slice(), heard.errors),
            (&[(44_100, 2)][..], 0)
        );
    }

    #[test]
    fn a_damaged_stream_never_gives_wild_samples() {
        for stream in [LC, HE, HE_V2] {
            let (params, packets) = demux(stream);
            let mut noise = 0x9e37_79b9_u32;
            for _ in 0..40 {
                let damaged: Vec<Packet> = packets
                    .iter()
                    .map(|packet| {
                        let mut packet = packet.clone();
                        noise ^= noise << 13;
                        noise ^= noise >> 17;
                        noise ^= noise << 5;
                        let at = noise as usize % packet.data.len();
                        packet.data[at] ^= (noise >> 24) as u8;
                        packet
                    })
                    .collect();
                let heard = listen(&params, &damaged);
                assert!(heard.samples.iter().all(|s| s.abs() <= 2.0));
            }
        }
    }

    #[test]
    fn a_broken_configuration_is_an_error_not_a_panic() {
        let (mut params, _) = demux(LC);
        params.with_extra_data(Box::new([0xff]));
        assert!(decoder(&params).is_err());
    }
}
