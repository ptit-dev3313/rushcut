use anyhow::{anyhow, Result};
use fdk_aac_rs::encoder::{
    Aot, Bitrate as AacBitrate, ChannelMode, Encoder as AacEncoder, EncoderError, Transport,
};
use muxide::api::{AacProfile, AudioCodec, Metadata, Muxer, MuxerBuilder, VideoCodec};
use openh264::encoder::{
    BitRate, Complexity, Encoder as H264Encoder, EncoderConfig, FrameRate, FrameType, IntraFramePeriod,
    RateControlMode, UsageType, VuiConfig,
};
use openh264::formats::YUVSlices;
use openh264::{OpenH264API, Timestamp};
use rayon::prelude::*;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct Mp4EncoderConfig {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub video_bitrate_bps: u32,
    pub audio_sample_rate: Option<u32>,
    pub audio_bitrate_bps: u32,
    pub title: Option<String>,
    /// Favors speed over compression, for live capture.
    pub realtime: bool,
}

/// Planar 4:2:0 frame, converted from RGB on all cores.
struct I420 {
    y: Vec<u8>,
    u: Vec<u8>,
    v: Vec<u8>,
}

/// 100% Rust MP4 writer: OpenH264 (H.264) + fdk-aac-rs (AAC-LC) + Muxide (fast-start MP4).
/// Zero external FFmpeg binaries required!
pub struct Mp4VideoWriter {
    width: u32,
    height: u32,
    fps: u32,
    h264: H264Encoder,
    muxer: Muxer<BufWriter<File>>,
    yuv: I420,
    last_pts: f64,
    frame_index: u64,
    audio_sample_rate: Option<u32>,
    audio_bitrate_bps: u32,
}

impl Mp4VideoWriter {
    pub fn create(path: &Path, cfg: Mp4EncoderConfig) -> Result<Self> {
        let width = (cfg.width & !1).max(2);
        let height = (cfg.height & !1).max(2);
        let fps = cfg.fps.max(1);

        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let enc_cfg = EncoderConfig::new()
            .usage_type(if cfg.realtime {
                UsageType::CameraVideoRealTime
            } else {
                UsageType::ScreenContentRealTime
            })
            .complexity(if cfg.realtime {
                Complexity::Low
            } else {
                Complexity::Medium
            })
            .bitrate(BitRate::from_bps(cfg.video_bitrate_bps.max(500_000)))
            .max_frame_rate(FrameRate::from_hz(fps as f32))
            .rate_control_mode(RateControlMode::Bitrate)
            .intra_frame_period(IntraFramePeriod::from_num_frames(fps * 2))
            .skip_frames(false)
            .vui(VuiConfig::bt709());

        let h264 = H264Encoder::with_api_config(OpenH264API::from_source(), enc_cfg)
            .map_err(|e| anyhow!("Failed to initialize OpenH264 encoder: {}", e))?;

        let file = File::create(path)?;
        let writer = BufWriter::new(file);

        let mut builder = MuxerBuilder::new(writer)
            .video(VideoCodec::H264, width, height, fps as f64)
            .with_fast_start(true);

        if let Some(sr) = cfg.audio_sample_rate {
            builder = builder.audio(AudioCodec::Aac(AacProfile::Lc), sr, 2);
        }

        if let Some(title) = cfg.title {
            builder = builder.with_metadata(Metadata::new().with_title(title).with_current_time());
        }

        let muxer = builder
            .build()
            .map_err(|e| anyhow!("Failed to initialize MP4 muxer: {}", e))?;

        Ok(Self {
            width,
            height,
            fps,
            h264,
            muxer,
            yuv: I420 {
                y: vec![0; (width * height) as usize],
                u: vec![0; (width * height / 4) as usize],
                v: vec![0; (width * height / 4) as usize],
            },
            last_pts: -1.0,
            frame_index: 0,
            audio_sample_rate: cfg.audio_sample_rate,
            audio_bitrate_bps: cfg.audio_bitrate_bps,
        })
    }

    /// Encodes a BGRA frame captured at `pts` seconds. Live capture can't keep a perfectly
    /// steady rate, so frames must carry their real time or playback speed would be wrong.
    pub fn write_bgra_frame_at(&mut self, bgra: &[u8], pts: f64) -> Result<()> {
        self.yuv.convert::<2, 0>(bgra, self.width as usize);
        self.encode_current_yuv(pts)
    }

    /// Encodes one RGBA frame at the next position of the constant frame rate.
    pub fn write_rgba_frame(&mut self, rgba: &[u8]) -> Result<()> {
        self.yuv.convert::<0, 2>(rgba, self.width as usize);
        self.encode_current_yuv(self.frame_index as f64 / self.fps as f64)
    }

    fn encode_current_yuv(&mut self, pts: f64) -> Result<()> {
        // The container needs strictly increasing times.
        let pts = pts.max(self.last_pts + 0.001).max(0.0);
        if self.frame_index == 0 {
            self.h264.force_intra_frame();
        }
        let (w, h) = (self.width as usize, self.height as usize);
        let source = YUVSlices::new(
            (&self.yuv.y, &self.yuv.u, &self.yuv.v),
            (w, h),
            (w, w / 2, w / 2),
        );
        let bitstream = self
            .h264
            .encode_at(&source, Timestamp::from_millis((pts * 1000.0) as u64))
            .map_err(|e| anyhow!("OpenH264 encode error: {}", e))?;

        let frame_type = bitstream.frame_type();
        let bytes = bitstream.to_vec();
        if !bytes.is_empty() {
            let is_keyframe = matches!(frame_type, FrameType::IDR | FrameType::I);
            self.muxer
                .write_video(pts, &bytes, is_keyframe)
                .map_err(|e| anyhow!("MP4 write_video error: {}", e))?;
            self.last_pts = pts;
        }
        self.frame_index += 1;
        Ok(())
    }

    /// Encodes interleaved stereo `f32` PCM into AAC-LC ADTS frames via pure-Rust `fdk-aac-rs`
    /// and writes them into the MP4 audio track.
    pub fn write_stereo_f32_audio(&mut self, pcm_stereo_f32: &[f32]) -> Result<()> {
        let Some(sample_rate) = self.audio_sample_rate else {
            return Ok(());
        };
        if pcm_stereo_f32.is_empty() {
            return Ok(());
        }

        let mut enc = AacEncoder::builder()
            .aot(Aot::AacLc)
            .sample_rate(sample_rate)
            .channel_mode(ChannelMode::Stereo)
            .bitrate(AacBitrate::Cbr(self.audio_bitrate_bps.clamp(64_000, 320_000)))
            .transport(Transport::Adts)
            .build()
            .map_err(|e| anyhow!("AAC encoder init error: {:?}", e))?;

        let info = enc
            .info()
            .map_err(|e| anyhow!("AAC encoder info error: {:?}", e))?;
        let frame_samples_per_ch = info.frame_length() as usize;
        let frame_total_samples = frame_samples_per_ch * 2;
        let mut out_buf = vec![0u8; (info.max_out_buf_bytes() as usize).max(4096)];

        // Convert f32 stereo to i16 stereo
        let mut pcm_i16: Vec<i16> = pcm_stereo_f32
            .iter()
            .map(|&s| (s.clamp(-1.0, 1.0) * 32767.0) as i16)
            .collect();

        // Pad final frame with zeros to a clean AAC frame boundary
        let rem = pcm_i16.len() % frame_total_samples;
        if rem != 0 {
            pcm_i16.resize(pcm_i16.len() + (frame_total_samples - rem), 0);
        }

        let mut audio_frame_idx: u64 = 0;
        let mut cursor = 0usize;
        while cursor < pcm_i16.len() {
            let end = (cursor + frame_total_samples).min(pcm_i16.len());
            let r = enc
                .encode(&pcm_i16[cursor..end], &mut out_buf)
                .map_err(|e| anyhow!("AAC encode error: {:?}", e))?;
            if r.out_bytes() > 0 {
                let pts = (audio_frame_idx * frame_samples_per_ch as u64) as f64
                    / sample_rate as f64;
                self.muxer
                    .write_audio(pts, &out_buf[..r.out_bytes()])
                    .map_err(|e| anyhow!("MP4 write_audio error: {}", e))?;
                audio_frame_idx += 1;
            }
            if r.in_samples() == 0 {
                break;
            }
            cursor += r.in_samples();
        }

        loop {
            match enc.flush(&mut out_buf) {
                Ok(r) if r.out_bytes() > 0 => {
                    let pts = (audio_frame_idx * frame_samples_per_ch as u64) as f64
                        / sample_rate as f64;
                    self.muxer
                        .write_audio(pts, &out_buf[..r.out_bytes()])
                        .map_err(|e| anyhow!("MP4 write_audio flush error: {}", e))?;
                    audio_frame_idx += 1;
                }
                Ok(_) => break,
                Err(EncoderError::EncodeEof) => break,
                Err(e) => return Err(anyhow!("AAC flush error: {:?}", e)),
            }
        }

        Ok(())
    }

    pub fn finish(self) -> Result<()> {
        self.muxer
            .finish_with_stats()
            .map_err(|e| anyhow!("MP4 finalize error: {}", e))?;
        Ok(())
    }
}

impl I420 {
    /// Converts 4-byte pixels with red at offset `R` and blue at `B`, using the same limited
    /// range coefficients as the openh264 crate (in 1/256 units).
    fn convert<const R: usize, const B: usize>(&mut self, px: &[u8], width: usize) {
        let row = width * 4;
        self.y
            .par_chunks_exact_mut(width * 2)
            .zip(self.u.par_chunks_exact_mut(width / 2))
            .zip(self.v.par_chunks_exact_mut(width / 2))
            .zip(px.par_chunks_exact(row * 2))
            .for_each(|(((y, u), v), px)| {
                for (y, px) in y.iter_mut().zip(px.chunks_exact(4)) {
                    let (r, g, b) = (px[R] as i32, px[1] as i32, px[B] as i32);
                    *y = ((66 * r + 129 * g + 25 * b + (16 << 8)) >> 8) as u8;
                }
                let (top, bottom) = px.split_at(row);
                let blocks = top.chunks_exact(8).zip(bottom.chunks_exact(8));
                for ((u, v), (t, d)) in u.iter_mut().zip(v.iter_mut()).zip(blocks) {
                    let sum = |c: usize| {
                        t[c] as i32 + t[c + 4] as i32 + d[c] as i32 + d[c + 4] as i32
                    };
                    let (r, g, b) = (sum(R), sum(1), sum(B));
                    *u = ((-38 * r - 74 * g + 112 * b + (128 << 10)) >> 10) as u8;
                    *v = ((112 * r - 94 * g - 18 * b + (128 << 10)) >> 10) as u8;
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mp4VideoStream;

    fn config(realtime: bool) -> Mp4EncoderConfig {
        Mp4EncoderConfig {
            width: 64,
            height: 64,
            fps: 60,
            video_bitrate_bps: 2_000_000,
            audio_sample_rate: None,
            audio_bitrate_bps: 0,
            title: None,
            realtime,
        }
    }

    #[test]
    fn captured_frames_keep_their_real_time() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let mut w = Mp4VideoWriter::create(file.path(), config(true)).unwrap();
        // 10 irregular frames over 2 s, far below the nominal 60 fps.
        for i in 0..10u32 {
            let jitter = if i % 2 == 1 { 0.05 } else { 0.0 };
            let frame = [200, 100, (i * 20) as u8, 255].repeat(64 * 64);
            w.write_bgra_frame_at(&frame, i as f64 * 0.2 + jitter).unwrap();
        }
        w.finish().unwrap();
        let dur = crate::probe_media(file.path()).unwrap().duration_sec;
        assert!((1.8..2.3).contains(&dur), "duration {dur}");
    }

    #[test]
    fn colors_survive_encoding_in_both_channel_orders() {
        for bgra in [false, true] {
            let file = tempfile::NamedTempFile::new().unwrap();
            let mut w = Mp4VideoWriter::create(file.path(), config(false)).unwrap();
            for i in 0..3 {
                if bgra {
                    let frame = [40, 120, 210, 255].repeat(64 * 64);
                    w.write_bgra_frame_at(&frame, i as f64 / 60.0).unwrap();
                } else {
                    w.write_rgba_frame(&[210, 120, 40, 255].repeat(64 * 64)).unwrap();
                }
            }
            w.finish().unwrap();
            let px = Mp4VideoStream::open(file.path())
                .unwrap()
                .decode_at(0.0)
                .unwrap()
                .rgba;
            for (got, want) in px[..3].iter().zip([210i32, 120, 40]) {
                assert!((*got as i32 - want).abs() < 12, "{:?} bgra={bgra}", &px[..3]);
            }
        }
    }
}
