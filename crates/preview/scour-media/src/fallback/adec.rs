//! Pure-Rust audio decoding via Symphonia and `symphonia-opus`.

use std::sync::OnceLock;

use symphonia::core::audio::{Channels, Position};
use symphonia::core::codecs::audio::well_known::*;
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::common::Tier;
use symphonia::core::packet::Packet;
use symphonia::core::units::{Duration as SymDuration, Timestamp};
use symphonia_opus::OpusDecoder;

fn registry() -> &'static CodecRegistry {
    static REG: OnceLock<CodecRegistry> = OnceLock::new();
    REG.get_or_init(|| {
        let mut reg = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut reg);
        reg.register_audio_decoder_at_tier::<OpusDecoder>(Tier::Fallback);
        reg
    })
}

pub(super) struct AudioDec {
    dec: Box<dyn AudioDecoder>,
    scratch_i16: Vec<i16>,
}

impl AudioDec {
    pub(super) fn from_params(params: &AudioCodecParameters) -> Option<Self> {
        let dec = registry()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .ok()?;
        Some(Self {
            dec,
            scratch_i16: Vec::new(),
        })
    }

    pub(super) fn from_wave_tag(
        tag: u16,
        channels: u16,
        rate: u32,
        bits_per_sample: u16,
        block_align: u16,
        extra: &[u8],
    ) -> Option<Self> {
        let codec = match tag {
            0x0001 => match bits_per_sample {
                8 => CODEC_ID_PCM_U8,
                16 => CODEC_ID_PCM_S16LE,
                24 => CODEC_ID_PCM_S24LE,
                32 => CODEC_ID_PCM_S32LE,
                _ => return None,
            },
            0x0003 => match bits_per_sample {
                32 => CODEC_ID_PCM_F32LE,
                64 => CODEC_ID_PCM_F64LE,
                _ => return None,
            },
            0x0002 => CODEC_ID_ADPCM_MS,
            0x0006 => CODEC_ID_PCM_ALAW,
            0x0007 => CODEC_ID_PCM_MULAW,
            0x0011 => CODEC_ID_ADPCM_IMA_WAV,
            0x0050 => CODEC_ID_MP2,
            0x0055 => CODEC_ID_MP3,
            0x00ff | 0x1600 | 0x1601 | 0x1610 => CODEC_ID_AAC,
            0x704f => CODEC_ID_OPUS,
            0xf1ac => CODEC_ID_FLAC,
            _ => return None,
        };
        let mut params = AudioCodecParameters::new();
        params.for_codec(codec);
        if rate > 0 {
            params.with_sample_rate(rate);
        }
        if channels > 0 {
            params.with_channels(channels_for(channels));
        }
        if bits_per_sample > 0 {
            params.with_bits_per_sample(u32::from(bits_per_sample));
            params.with_bits_per_coded_sample(u32::from(bits_per_sample));
        }
        if block_align > 0 && matches!(tag, 0x0002 | 0x0011) && channels > 0 {
            let samples_per_block = extra
                .get(..2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .filter(|&n| n > 0)
                .unwrap_or_else(|| (block_align.saturating_sub(4 * channels)) * 2 / channels + 1);
            params.with_frames_per_block(u64::from(samples_per_block));
        }
        if !extra.is_empty() {
            params.with_extra_data(extra.to_vec().into_boxed_slice());
        }
        Self::from_params(&params)
    }

    pub(super) fn mpeg_audio() -> Option<Self> {
        let mut params = AudioCodecParameters::new();
        params.for_codec(CODEC_ID_MP3);
        Self::from_params(&params)
    }

    pub(super) fn reset(&mut self) {
        self.dec.reset();
    }

    /// Decode one audio packet to stereo/mono interleaved `i16` PCM, returning
    /// `(sample_rate, out_channels)` where `out_channels` is `1` or `2`.
    pub(super) fn decode_i16(&mut self, data: &[u8], out: &mut Vec<i16>) -> Option<(u32, u16)> {
        if data.is_empty() {
            return None;
        }
        let pkt = Packet::new(0, Timestamp::from(0u32), SymDuration::from(0u64), data);
        let buf = self.dec.decode(&pkt).ok()?;
        let rate = buf.spec().rate();
        let ch = buf.spec().channels().count();
        if rate == 0 || ch == 0 || buf.frames() == 0 {
            return None;
        }
        if ch <= 2 {
            out.clear();
            buf.copy_to_vec_interleaved(out);
            Some((rate, ch as u16))
        } else {
            self.scratch_i16.clear();
            buf.copy_to_vec_interleaved(&mut self.scratch_i16);
            out.clear();
            out.reserve(buf.frames() * 2);
            for frame in self.scratch_i16.chunks_exact(ch) {
                out.push(frame[0]);
                out.push(frame[1]);
            }
            Some((rate, 2))
        }
    }

    /// Decode one audio packet to interleaved `f32` samples for waveform peaks.
    pub(super) fn decode_f32(&mut self, data: &[u8], out: &mut Vec<f32>) -> Option<(u32, u32)> {
        if data.is_empty() {
            return None;
        }
        let pkt = Packet::new(0, Timestamp::from(0u32), SymDuration::from(0u64), data);
        let buf = self.dec.decode(&pkt).ok()?;
        let rate = buf.spec().rate();
        let ch = buf.spec().channels().count() as u32;
        if rate == 0 || ch == 0 || buf.frames() == 0 {
            return None;
        }
        out.clear();
        buf.copy_to_vec_interleaved(out);
        Some((rate, ch))
    }
}

fn channels_for(n: u16) -> Channels {
    match n {
        1 => Channels::Positioned(Position::FRONT_CENTER),
        2 => Channels::Positioned(Position::FRONT_LEFT | Position::FRONT_RIGHT),
        other => Channels::Discrete(other),
    }
}
