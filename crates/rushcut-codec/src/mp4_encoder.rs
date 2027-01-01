use crate::aac::AacTrack;
use crate::mp4_muxer::{Mp4Muxer, VideoTrack};
use anyhow::{anyhow, bail, Result};
use openh264::encoder::{
    BitRate, Complexity, EncodedBitStream, Encoder as H264Encoder, EncoderConfig, FrameRate, FrameType, IntraFramePeriod,
    RateControlMode, UsageType, VuiConfig,
};
use openh264::formats::YUVSlices;
use openh264::{OpenH264API, Timestamp};
use rayon::prelude::*;
use std::fs::File;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct Mp4EncoderConfig {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub video_bitrate_bps: u32,
    pub title: Option<String>,
    /// Number of frames to come, if known. The video can then start playing online before it is
    /// fully downloaded.
    pub expected_frames: Option<u64>,
    /// Favors speed over compression, for live capture.
    pub realtime: bool,
}

/// Planar 4:2:0 frame, converted from RGB on all cores.
struct I420 {
    y: Vec<u8>,
    u: Vec<u8>,
    v: Vec<u8>,
}

/// Encodes frames (OpenH264) and sound (Fraunhofer's AAC encoder) into an MP4 file.
pub struct Mp4VideoWriter {
    cfg: Mp4EncoderConfig,
    h264: H264Encoder,
    /// Handed to the muxer at the first frame, which describes the video format.
    file: Option<File>,
    muxer: Option<Mp4Muxer>,
    audio: Option<AacTrack>,
    yuv: I420,
    last_pts: f64,
    frame_index: u64,
}

impl Mp4VideoWriter {
    pub fn create(path: &Path, mut cfg: Mp4EncoderConfig) -> Result<Self> {
        cfg.width = (cfg.width & !1).max(2);
        cfg.height = (cfg.height & !1).max(2);
        cfg.fps = cfg.fps.max(1);
        let (width, height, fps) = (cfg.width, cfg.height, cfg.fps);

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

        // Opened right away, so that a folder that can't be written to is reported at once.
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)?;

        Ok(Self {
            cfg,
            h264,
            file: Some(file),
            muxer: None,
            audio: None,
            yuv: I420 {
                y: vec![0; (width * height) as usize],
                u: vec![0; (width * height / 4) as usize],
                v: vec![0; (width * height / 4) as usize],
            },
            last_pts: -1.0,
            frame_index: 0,
        })
    }

    /// Encodes the soundtrack, given as interleaved stereo samples. Call it before the first frame, so
    /// that sound and picture can be stored side by side.
    pub fn set_stereo_audio(&mut self, pcm: Vec<f32>, sample_rate: u32, bitrate: u32) -> Result<()> {
        if self.muxer.is_some() {
            bail!("the sound must be set before the first frame");
        }
        if !pcm.is_empty() {
            let bitrate = bitrate.clamp(64_000, 320_000);
            self.audio = Some(AacTrack::encode(pcm, sample_rate, bitrate)?);
        }
        Ok(())
    }

    /// Encodes a BGRA frame captured at `pts` seconds. Live capture can't keep a perfectly
    /// steady rate, so frames must carry their real time or playback speed would be wrong.
    pub fn write_bgra_frame_at(&mut self, bgra: &[u8], pts: f64) -> Result<()> {
        self.yuv.convert::<2, 0>(bgra, self.cfg.width as usize);
        self.encode_current_yuv(pts)
    }

    /// Encodes one RGBA frame at the next position of the constant frame rate.
    pub fn write_rgba_frame(&mut self, rgba: &[u8]) -> Result<()> {
        self.yuv.convert::<0, 2>(rgba, self.cfg.width as usize);
        self.encode_current_yuv(self.frame_index as f64 / self.cfg.fps as f64)
    }

    fn encode_current_yuv(&mut self, pts: f64) -> Result<()> {
        // The container needs strictly increasing times.
        let pts = pts.max(self.last_pts + 0.001).max(0.0);
        if self.frame_index == 0 {
            self.h264.force_intra_frame();
        }
        let (w, h) = (self.cfg.width as usize, self.cfg.height as usize);
        let source = YUVSlices::new(
            (&self.yuv.y, &self.yuv.u, &self.yuv.v),
            (w, h),
            (w, w / 2, w / 2),
        );
        let bitstream = self
            .h264
            .encode_at(&source, Timestamp::from_millis((pts * 1000.0) as u64))
            .map_err(|e| anyhow!("OpenH264 encode error: {}", e))?;

        let is_keyframe = matches!(bitstream.frame_type(), FrameType::IDR | FrameType::I);
        let frame = Mp4Frame::from_bitstream(&bitstream);
        if !frame.data.is_empty() {
            let muxer = match &mut self.muxer {
                Some(muxer) => muxer,
                none => {
                    let (Some(file), Some(sps), Some(pps)) =
                        (self.file.take(), frame.sps, frame.pps)
                    else {
                        bail!("the first frame doesn't describe the video format");
                    };
                    none.insert(Mp4Muxer::create(
                        file,
                        VideoTrack {
                            width: self.cfg.width,
                            height: self.cfg.height,
                            fps: self.cfg.fps,
                            sps,
                            pps,
                        },
                        self.audio.take(),
                        self.cfg.expected_frames,
                    )?)
                }
            };
            muxer.write_video(pts, frame.data, is_keyframe)?;
            self.last_pts = pts;
        }
        self.frame_index += 1;
        Ok(())
    }

    pub fn finish(self) -> Result<()> {
        self.muxer
            .ok_or_else(|| anyhow!("the video has no frames"))?
            .finish(self.cfg.title.as_deref())
    }
}

/// An encoded frame laid out for MP4: NAL units behind their length rather than a start code,
/// and the stream parameters kept apart.
#[derive(Default)]
struct Mp4Frame {
    data: Vec<u8>,
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
}

impl Mp4Frame {
    fn from_bitstream(bitstream: &EncodedBitStream) -> Self {
        const SPS: u8 = 7;
        const PPS: u8 = 8;
        let mut frame = Self::default();
        let layers = (0..bitstream.num_layers()).filter_map(|i| bitstream.layer(i));
        for layer in layers {
            for nal in (0..layer.nal_count()).filter_map(|i| layer.nal_unit(i)) {
                // Start codes are zeros followed by a one.
                let start = nal.iter().position(|&b| b != 0).map_or(nal.len(), |i| i + 1);
                let nal = &nal[start..];
                match nal.first().map(|b| b & 0x1f) {
                    None => {}
                    Some(SPS) => frame.sps = Some(nal.to_vec()),
                    Some(PPS) => frame.pps = Some(nal.to_vec()),
                    Some(_) => {
                        frame.data.extend((nal.len() as u32).to_be_bytes());
                        frame.data.extend(nal);
                    }
                }
            }
        }
        frame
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
            title: None,
            expected_frames: None,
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
    fn exports_keep_the_sound_in_sync_and_the_index_first() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let cfg = Mp4EncoderConfig {
            title: Some("Été".into()),
            expected_frames: Some(60),
            ..config(false)
        };
        let mut w = Mp4VideoWriter::create(file.path(), cfg).unwrap();
        // Silence, then a tone from 0.5 s up to the very end.
        let pcm = (0..48_000u32)
            .flat_map(|i| {
                let tone = (i as f32 * 0.13).sin() * 0.5;
                [if i < 24_000 { 0.0 } else { tone }; 2]
            })
            .collect();
        w.set_stereo_audio(pcm, 48_000, 128_000).unwrap();
        for _ in 0..60 {
            w.write_rgba_frame(&[90; 64 * 64 * 4]).unwrap();
        }
        w.finish().unwrap();

        let bytes = std::fs::read(file.path()).unwrap();
        let find = |name: &[u8]| bytes.windows(name.len()).position(|w| w == name).unwrap();
        assert!(find(b"moov") < find(b"mdat"));
        find("Été".as_bytes());
        let info = crate::probe_media(file.path()).unwrap();
        assert!((info.duration_sec - 1.0).abs() < 0.001, "{info:?}");

        let sound = crate::decode_audio_to_stereo_48k(file.path()).unwrap();
        let start = sound.chunks(2).position(|s| s[0].abs() > 0.1).unwrap();
        assert!(start.abs_diff(24_000) < 100, "tone starts at {start}");
        let end = &sound[47_500 * 2..48_000 * 2];
        assert!(end.iter().any(|s| s.abs() > 0.3), "the end is missing");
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
