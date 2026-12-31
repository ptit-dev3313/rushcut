use anyhow::{anyhow, Result};
use fdk_aac_rs::encoder::{
    Aot, Bitrate as AacBitrate, ChannelMode, Encoder as AacEncoder, EncoderError, Transport,
};
use muxide::api::{AacProfile, AudioCodec, Metadata, Muxer, MuxerBuilder, VideoCodec};
use openh264::encoder::{
    BitRate, Encoder as H264Encoder, EncoderConfig, FrameRate, FrameType, IntraFramePeriod,
    RateControlMode, UsageType, VuiConfig,
};
use openh264::formats::{BgraSliceU8, RgbaSliceU8, YUVBuffer};
use openh264::OpenH264API;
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
}

/// 100% Rust MP4 writer: OpenH264 (H.264) + fdk-aac-rs (AAC-LC) + Muxide (fast-start MP4).
/// Zero external FFmpeg binaries required!
pub struct Mp4VideoWriter {
    width: u32,
    height: u32,
    fps: u32,
    h264: H264Encoder,
    muxer: Muxer<BufWriter<File>>,
    yuv: YUVBuffer,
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
            .usage_type(UsageType::ScreenContentRealTime)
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
            yuv: YUVBuffer::new(width as usize, height as usize),
            frame_index: 0,
            audio_sample_rate: cfg.audio_sample_rate,
            audio_bitrate_bps: cfg.audio_bitrate_bps,
        })
    }

    /// Encodes and muxes one BGRA8888 frame (e.g. directly from Windows screen capture).
    pub fn write_bgra_frame(&mut self, bgra: &[u8]) -> Result<()> {
        let src = BgraSliceU8::new(bgra, (self.width as usize, self.height as usize));
        self.yuv.read_rgb(src);
        self.encode_current_yuv()
    }

    /// Encodes and muxes one RGBA8888 frame (e.g. from the Cap-style compositor).
    pub fn write_rgba_frame(&mut self, rgba: &[u8]) -> Result<()> {
        let src = RgbaSliceU8::new(rgba, (self.width as usize, self.height as usize));
        self.yuv.read_rgb(src);
        self.encode_current_yuv()
    }

    fn encode_current_yuv(&mut self) -> Result<()> {
        if self.frame_index == 0 {
            self.h264.force_intra_frame();
        }
        let bitstream = self
            .h264
            .encode(&self.yuv)
            .map_err(|e| anyhow!("OpenH264 encode error: {}", e))?;

        let frame_type = bitstream.frame_type();
        let bytes = bitstream.to_vec();
        if !bytes.is_empty() {
            let is_keyframe = matches!(frame_type, FrameType::IDR | FrameType::I);
            let pts = self.frame_index as f64 / self.fps as f64;
            self.muxer
                .write_video(pts, &bytes, is_keyframe)
                .map_err(|e| anyhow!("MP4 write_video error: {}", e))?;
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
