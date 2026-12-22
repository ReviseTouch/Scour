//! Pure-Rust video decoders: H.264, H.265 (HEVC), AV1, MPEG-4 Part 2 (DivX /
//! XviD), VP8, MPEG-1, and Motion JPEG.

use zune_jpeg::zune_core::bytestream::ZCursor;

use super::yuv;
use crate::Frame;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum VideoCodec {
    H264,
    Hevc,
    Av1,
    Mpeg4,
    Vp8,
    Mpeg1,
    Mjpeg,
}

enum State {
    H264 {
        dec: Box<rusty_h264_decoder::Decoder>,
        nal_len: usize,
        headers: Vec<u8>,
    },
    Hevc {
        dec: Box<heifer_hevc_dec::SequenceDecoder>,
        nal_len: usize,
        headers: Vec<u8>,
    },
    Av1 {
        dec: Box<heifer_av1_dec::Decoder>,
        seq_obus: Vec<u8>,
    },
    Mpeg4 {
        dec: Box<oxideav_mpeg4video::Mpeg4VideoDecoder>,
        vol: Vec<u8>,
        size: Option<(u32, u32)>,
    },
    Vp8(Box<vp8_decoder::Decoder>),
    Mpeg1(Box<plmpeg::Decoder>),
    Mjpeg,
}

pub(super) struct VideoDec {
    state: State,
}

impl VideoDec {
    pub(super) fn new(codec: VideoCodec, extra: &[u8], size: Option<(u32, u32)>) -> Self {
        let state = match codec {
            VideoCodec::H264 => {
                let (nal_len, headers) = parse_avcc(extra);
                let mut dec = Box::new(rusty_h264_decoder::Decoder::new());
                if !headers.is_empty() {
                    let _ = dec.decode(&headers);
                }
                State::H264 {
                    dec,
                    nal_len,
                    headers,
                }
            }
            VideoCodec::Hevc => {
                let (nal_len, headers) = parse_hvcc(extra);
                let mut dec = Box::new(heifer_hevc_dec::SequenceDecoder::new(
                    heifer_hevc_dec::DecodeOptions::default(),
                ));
                if !headers.is_empty() {
                    let _ = dec.add_parameter_sets(&headers);
                }
                State::Hevc {
                    dec,
                    nal_len,
                    headers,
                }
            }
            VideoCodec::Av1 => {
                let seq_obus = parse_av1c(extra);
                let dec = Box::new(heifer_av1_dec::Decoder::new());
                State::Av1 { dec, seq_obus }
            }
            VideoCodec::Mpeg4 => {
                let mut dec = make_mpeg4();
                let vol = extra.to_vec();
                if !vol.is_empty() {
                    let _ = dec.decode(&vol);
                }
                State::Mpeg4 { dec, vol, size }
            }
            VideoCodec::Vp8 => State::Vp8(Box::new(vp8_decoder::Decoder::new())),
            VideoCodec::Mpeg1 => State::Mpeg1(Box::new(plmpeg::Decoder::new())),
            VideoCodec::Mjpeg => State::Mjpeg,
        };
        Self { state }
    }

    pub(super) fn reset(&mut self) {
        match &mut self.state {
            State::H264 { dec, headers, .. } => {
                **dec = rusty_h264_decoder::Decoder::new();
                if !headers.is_empty() {
                    let _ = dec.decode(headers);
                }
            }
            State::Hevc { dec, headers, .. } => {
                dec.reset();
                if !headers.is_empty() {
                    let _ = dec.add_parameter_sets(headers);
                }
            }
            State::Av1 { dec, .. } => {
                **dec = heifer_av1_dec::Decoder::new();
            }
            State::Mpeg4 { dec, vol, .. } => {
                **dec = *make_mpeg4();
                if !vol.is_empty() {
                    let _ = dec.decode(vol);
                }
            }
            State::Vp8(dec) => dec.reset(),
            State::Mpeg1(dec) => dec.reset(),
            State::Mjpeg => {}
        }
    }

    pub(super) fn decode(&mut self, packet: &[u8], fit: (u32, u32)) -> Vec<Frame> {
        if packet.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        match &mut self.state {
            State::H264 { dec, nal_len, .. } => {
                let buf;
                let stream = if *nal_len > 0 && !is_annex_b(packet) {
                    buf = packet_to_annex_b(packet, *nal_len);
                    &buf
                } else {
                    packet
                };
                if let Ok(Some(f)) = dec.decode(stream) {
                    if let Some(img) = yuv::i420_u8(
                        &f.y,
                        f.width,
                        &f.u,
                        f.width.div_ceil(2),
                        &f.v,
                        f.width as u32,
                        f.height as u32,
                        fit,
                    ) {
                        out.push(img);
                    }
                    dec.recycle_frame(f);
                }
            }
            State::Hevc { dec, nal_len, .. } => {
                let buf;
                let stream = if *nal_len > 0 && !is_annex_b(packet) {
                    buf = packet_to_annex_b(packet, *nal_len);
                    &buf
                } else {
                    packet
                };
                if let Ok(frames) = dec.decode_in_display_order(stream) {
                    for f in frames {
                        if let Some(img) = hevc_to_rgba(&f, fit) {
                            out.push(img);
                        }
                    }
                }
            }
            State::Av1 { dec, seq_obus } => {
                if let Ok(coded) = heifer_av1_dec::frames(packet, seq_obus) {
                    for cf in &coded {
                        if let Ok(Some(pic)) = dec.decode(cf)
                            && let Some(img) = av1_to_rgba(&pic, fit)
                        {
                            out.push(img);
                        }
                    }
                }
            }
            State::Mpeg4 { dec, size, .. } => {
                if let Ok(frames) = dec.decode(packet) {
                    let vol_sz = dec
                        .vol()
                        .map(|v| (u32::from(v.width), u32::from(v.height)))
                        .or(*size);
                    for f in frames {
                        if let Some(img) = mpeg4_to_rgba(&f, vol_sz, fit) {
                            out.push(img);
                        }
                    }
                }
            }
            State::Vp8(dec) => {
                if let Ok(Some(pic)) = dec.decode(packet)
                    && let Some(img) = yuv::i420_u8(
                        pic.y,
                        pic.y_stride,
                        pic.u,
                        pic.uv_stride,
                        pic.v,
                        pic.width,
                        pic.height,
                        fit,
                    )
                {
                    out.push(img);
                }
            }
            State::Mpeg1(dec) => {
                if dec.push(packet).is_ok() {
                    while let Ok(plmpeg::DecodeStatus::FrameReady) = dec.decode() {
                        if let Some(f) = dec.frame()
                            && let Some(img) = yuv::i420_u8(
                                &f.y.data,
                                f.y.width,
                                &f.cb.data,
                                f.cb.width,
                                &f.cr.data,
                                f.width as u32,
                                f.height as u32,
                                fit,
                            )
                        {
                            out.push(img);
                        }
                    }
                }
            }
            State::Mjpeg => {
                if let Some(img) = decode_mjpeg(packet, fit) {
                    out.push(img);
                }
            }
        }
        out
    }
}

fn make_mpeg4() -> Box<oxideav_mpeg4video::Mpeg4VideoDecoder> {
    let mut opts = oxideav_mpeg4video::DecodeOptions::default();
    opts.ecosystem_compat = true;
    opts.error_concealment = true;
    Box::new(oxideav_mpeg4video::Mpeg4VideoDecoder::with_options(opts))
}

fn hevc_to_rgba(f: &heifer_hevc_dec::Frame, fit: (u32, u32)) -> Option<Frame> {
    let mono = f.chroma_format == 0;
    let (sub_x, sub_y) = match f.chroma_format {
        1 => (1, 1),
        2 => (1, 0),
        _ => (0, 0),
    };
    yuv::planar_u16(
        &f.planes[0],
        &f.planes[1],
        &f.planes[2],
        [
            f.widths[0] as usize,
            f.widths[1] as usize,
            f.widths[2] as usize,
        ],
        [
            f.heights[0] as usize,
            f.heights[1] as usize,
            f.heights[2] as usize,
        ],
        f.bit_depth,
        sub_x,
        sub_y,
        mono,
        f.full_range,
        f.widths[0],
        f.heights[0],
        fit,
    )
}

fn av1_to_rgba(p: &heifer_av1_dec::Picture, fit: (u32, u32)) -> Option<Frame> {
    let mono = p.planes.len() < 3;
    let sx = usize::from(p.subsampling_x);
    let sy = usize::from(p.subsampling_y);
    let cw = (p.width as usize + sx) >> sx;
    let ch = (p.height as usize + sy) >> sy;
    let empty: &[u16] = &[];
    yuv::planar_u16(
        p.planes.first().map_or(empty, Vec::as_slice),
        p.planes.get(1).map_or(empty, Vec::as_slice),
        p.planes.get(2).map_or(empty, Vec::as_slice),
        [p.width as usize, cw, cw],
        [p.height as usize, ch, ch],
        [p.bit_depth, p.bit_depth],
        sx,
        sy,
        mono,
        false,
        p.width,
        p.height,
        fit,
    )
}

fn mpeg4_to_rgba(
    f: &oxideav_mpeg4video::DecodedFrame,
    display: Option<(u32, u32)>,
    fit: (u32, u32),
) -> Option<Frame> {
    let fw = f.width() as u32;
    let fh = f.height() as u32;
    let (dw, dh) = display
        .filter(|&(w, h)| w > 0 && h > 0 && w <= fw && h <= fh)
        .unwrap_or((fw, fh));
    if f.is_wide() {
        let depth = f.bits_per_pixel() as u8;
        yuv::planar_u16(
            f.luma_samples16()?,
            f.cb_samples16()?,
            f.cr_samples16()?,
            [f.width(), f.width() / 2, f.width() / 2],
            [f.height(), f.height() / 2, f.height() / 2],
            [depth, depth],
            1,
            1,
            false,
            false,
            dw,
            dh,
            fit,
        )
    } else {
        yuv::i420_u8(
            f.luma_samples(),
            f.width(),
            f.cb_samples(),
            f.width() / 2,
            f.cr_samples(),
            dw,
            dh,
            fit,
        )
    }
}

fn decode_mjpeg(bytes: &[u8], fit: (u32, u32)) -> Option<Frame> {
    let mut dec = zune_jpeg::JpegDecoder::new(ZCursor::new(bytes));
    let pixels = dec.decode().ok()?;
    let info = dec.info()?;
    let ch = usize::from(info.components);
    yuv::scale_rgb(
        &pixels,
        ch,
        u32::from(info.width),
        u32::from(info.height),
        fit,
    )
}

fn is_annex_b(b: &[u8]) -> bool {
    b.starts_with(&[0, 0, 0, 1]) || b.starts_with(&[0, 0, 1])
}

fn parse_avcc(extra: &[u8]) -> (usize, Vec<u8>) {
    if is_annex_b(extra) {
        return (0, extra.to_vec());
    }
    if extra.len() < 7 || extra[0] != 1 {
        return (0, Vec::new());
    }
    let nal_len = usize::from((extra[4] & 0x03) + 1);
    let mut out = Vec::new();
    let mut pos = 6usize;
    let num_sps = usize::from(extra[5] & 0x1f);
    for _ in 0..num_sps {
        let Some(len) = read_u16_be(extra, &mut pos) else {
            return (nal_len, out);
        };
        let Some(nal) = extra.get(pos..pos + len) else {
            return (nal_len, out);
        };
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(nal);
        pos += len;
    }
    if let Some(&num_pps) = extra.get(pos) {
        pos += 1;
        for _ in 0..usize::from(num_pps) {
            let Some(len) = read_u16_be(extra, &mut pos) else {
                break;
            };
            let Some(nal) = extra.get(pos..pos + len) else {
                break;
            };
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(nal);
            pos += len;
        }
    }
    (nal_len, out)
}

fn parse_hvcc(extra: &[u8]) -> (usize, Vec<u8>) {
    if is_annex_b(extra) {
        return (0, extra.to_vec());
    }
    if extra.len() < 23 {
        return (0, Vec::new());
    }
    let nal_len = usize::from((extra[21] & 0x03) + 1);
    let arrays = usize::from(extra[22]);
    let mut out = Vec::new();
    let mut pos = 23usize;
    for _ in 0..arrays {
        if pos + 3 > extra.len() {
            break;
        }
        pos += 1;
        let Some(count) = read_u16_be(extra, &mut pos) else {
            break;
        };
        for _ in 0..count {
            let Some(len) = read_u16_be(extra, &mut pos) else {
                break;
            };
            let Some(nal) = extra.get(pos..pos + len) else {
                break;
            };
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(nal);
            pos += len;
        }
    }
    (nal_len, out)
}

fn parse_av1c(extra: &[u8]) -> Vec<u8> {
    if extra.len() > 4 && (extra[0] & 0x80) != 0 {
        extra[4..].to_vec()
    } else {
        extra.to_vec()
    }
}

fn read_u16_be(buf: &[u8], pos: &mut usize) -> Option<usize> {
    let b = buf.get(*pos..*pos + 2)?;
    *pos += 2;
    Some(usize::from(u16::from_be_bytes([b[0], b[1]])))
}

fn packet_to_annex_b(data: &[u8], nal_len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 16);
    let mut pos = 0usize;
    while pos + nal_len <= data.len() {
        let len = match nal_len {
            1 => usize::from(data[pos]),
            2 => usize::from(u16::from_be_bytes([data[pos], data[pos + 1]])),
            3 => {
                (usize::from(data[pos]) << 16)
                    | (usize::from(data[pos + 1]) << 8)
                    | usize::from(data[pos + 2])
            }
            _ => u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]])
                as usize,
        };
        pos += nal_len;
        let Some(nal) = data.get(pos..pos + len) else {
            break;
        };
        if !nal.is_empty() {
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(nal);
        }
        pos += len;
    }
    out
}
