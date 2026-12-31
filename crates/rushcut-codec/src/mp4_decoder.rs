use anyhow::{anyhow, Result};
use mp4::{Mp4Reader, TrackType};
use openh264::decoder::Decoder as H264Decoder;
use openh264::formats::YUVSource;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct MediaProbeInfo {
    pub duration_sec: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    pub has_audio: bool,
    pub has_video: bool,
}

#[derive(Debug, Clone)]
pub struct DecodedRgba {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Probes MP4 or WAV/audio metadata 100% in pure Rust (zero ffprobe!).
pub fn probe_media(path: &Path) -> Result<MediaProbeInfo> {
    // 1. Try MP4 container first
    if let Ok(file) = File::open(path) {
        if let Ok(size) = file.metadata().map(|m| m.len()) {
            let reader = BufReader::new(file);
            if let Ok(mp4) = Mp4Reader::read_header(reader, size) {
                let mut width = 0u32;
                let mut height = 0u32;
                let mut fps = 30.0f32;
                let mut has_video = false;
                let mut has_audio = false;
                let mut duration_sec = mp4.duration().as_secs_f64();

                for track in mp4.tracks().values() {
                    if let Ok(tt) = track.track_type() {
                        match tt {
                            TrackType::Video => {
                                has_video = true;
                                width = track.width() as u32;
                                height = track.height() as u32;
                                let td = track.duration().as_secs_f64();
                                if td > duration_sec {
                                    duration_sec = td;
                                }
                                let count = track.sample_count();
                                if td > 0.01 && count > 0 {
                                    fps = (count as f64 / td) as f32;
                                }
                            }
                            TrackType::Audio => {
                                has_audio = true;
                                let td = track.duration().as_secs_f64();
                                if td > duration_sec {
                                    duration_sec = td;
                                }
                            }
                            _ => {}
                        }
                    }
                }

                return Ok(MediaProbeInfo {
                    duration_sec: duration_sec.max(0.1),
                    width,
                    height,
                    fps: fps.clamp(1.0, 240.0),
                    has_audio,
                    has_video,
                });
            }
        }
    }

    // 2. Try WAV via hound
    if let Ok(wav) = hound::WavReader::open(path) {
        let spec = wav.spec();
        let dur = wav.duration() as f64 / spec.sample_rate.max(1) as f64;
        return Ok(MediaProbeInfo {
            duration_sec: dur.max(0.1),
            width: 0,
            height: 0,
            fps: 0.0,
            has_audio: true,
            has_video: false,
        });
    }

    // 3. Fallback: decode audio duration via Symphonia
    if let Ok(pcm) = crate::audio_decoder::decode_audio_to_stereo_48k(path) {
        let dur = (pcm.len() / 2) as f64 / 48_000.0;
        if dur > 0.01 {
            return Ok(MediaProbeInfo {
                duration_sec: dur,
                width: 0,
                height: 0,
                fps: 0.0,
                has_audio: true,
                has_video: false,
            });
        }
    }

    Err(anyhow!("Unsupported or unreadable media file: {:?}", path))
}

/// Sequential pure-Rust MP4 H.264 video stream decoder using `mp4` + `openh264`.
pub struct Mp4VideoStream {
    reader: Mp4Reader<BufReader<File>>,
    track_id: u32,
    sample_count: u32,
    timescale: u32,
    next_sample_id: u32,
    decoder: H264Decoder,
    sps_pps_annex_b: Vec<u8>,
    last_frame: Option<DecodedRgba>,
    last_pts_sec: f64,
}

impl Mp4VideoStream {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let size = file.metadata()?.len();
        let reader = Mp4Reader::read_header(BufReader::new(file), size)
            .map_err(|e| anyhow!("MP4 header read failed: {}", e))?;

        let (track_id, sample_count, timescale, sps_pps_annex_b) = {
            let track = reader
                .tracks()
                .values()
                .find(|t| matches!(t.track_type(), Ok(TrackType::Video)))
                .ok_or_else(|| anyhow!("No video track found in MP4"))?;

            let mut header = Vec::new();
            if let Ok(sps) = track.sequence_parameter_set() {
                header.extend_from_slice(&[0, 0, 0, 1]);
                header.extend_from_slice(sps);
            }
            if let Ok(pps) = track.picture_parameter_set() {
                header.extend_from_slice(&[0, 0, 0, 1]);
                header.extend_from_slice(pps);
            }
            (
                track.track_id(),
                track.sample_count(),
                track.timescale().max(1),
                header,
            )
        };

        let mut decoder = H264Decoder::new()
            .map_err(|e| anyhow!("Failed to initialize OpenH264 decoder: {}", e))?;

        // Prime decoder with SPS/PPS from MP4 avcC box
        if !sps_pps_annex_b.is_empty() {
            let _ = decoder.decode(&sps_pps_annex_b);
        }

        Ok(Self {
            reader,
            track_id,
            sample_count,
            timescale,
            next_sample_id: 1,
            decoder,
            sps_pps_annex_b,
            last_frame: None,
            last_pts_sec: -1.0,
        })
    }

    /// Seeks cleanly to the nearest preceding keyframe before `target_sec` and decodes up to `target_sec`.
    pub fn decode_at(&mut self, target_sec: f64) -> Result<DecodedRgba> {
        let target_ts = (target_sec.max(0.0) * self.timescale as f64) as u64;

        // Find sample index closest to target_ts and its preceding sync (keyframe) sample
        let mut target_sample = 1u32;
        let mut last_sync = 1u32;

        for sid in 1..=self.sample_count {
            if let Ok(Some(s)) = self.reader.read_sample(self.track_id, sid) {
                if s.is_sync {
                    last_sync = sid;
                }
                target_sample = sid;
                if s.start_time >= target_ts {
                    break;
                }
            }
        }

        // Reset decoder & start from keyframe
        self.decoder = H264Decoder::new()
            .map_err(|e| anyhow!("Decoder reset failed: {}", e))?;
        if !self.sps_pps_annex_b.is_empty() {
            let _ = self.decoder.decode(&self.sps_pps_annex_b);
        }

        for sid in last_sync..=target_sample {
            self.decode_sample(sid)?;
        }
        self.next_sample_id = target_sample + 1;

        self.last_frame
            .clone()
            .ok_or_else(|| anyhow!("No video frame decoded at {:.2}s", target_sec))
    }

    /// Fast sequential advance for export: decodes forward until `pts >= target_sec`.
    pub fn frame_at_or_advance(&mut self, target_sec: f64) -> Option<DecodedRgba> {
        if self.last_pts_sec > target_sec + 0.5 {
            return self.decode_at(target_sec).ok();
        }
        while self.next_sample_id <= self.sample_count && self.last_pts_sec < target_sec {
            let sid = self.next_sample_id;
            self.next_sample_id += 1;
            if self.decode_sample(sid).is_err() {
                break;
            }
        }
        self.last_frame.clone()
    }

    fn decode_sample(&mut self, sample_id: u32) -> Result<()> {
        let Some(sample) = self
            .reader
            .read_sample(self.track_id, sample_id)
            .map_err(|e| anyhow!("MP4 sample read error: {}", e))?
        else {
            return Ok(());
        };

        self.last_pts_sec = sample.start_time as f64 / self.timescale as f64;
        let annex_b = avcc_to_annex_b(&sample.bytes);

        if let Ok(Some(yuv)) = self.decoder.decode(&annex_b) {
            let (w, h) = yuv.dimensions();
            let mut rgba = vec![0u8; w * h * 4];
            yuv.write_rgba8(&mut rgba);
            self.last_frame = Some(DecodedRgba {
                width: w as u32,
                height: h as u32,
                rgba,
            });
        }
        Ok(())
    }
}

/// Convenience one-shot frame extractor scaled to `(target_w, target_h)` for timeline preview.
pub fn decode_frame_rgba_at(
    path: &Path,
    time_sec: f64,
    target_w: u32,
    target_h: u32,
) -> Result<Vec<u8>> {
    let mut stream = Mp4VideoStream::open(path)?;
    let frame = stream.decode_at(time_sec)?;
    if frame.width == target_w && frame.height == target_h {
        return Ok(frame.rgba);
    }
    Ok(resize_rgba_nearest(
        &frame.rgba,
        frame.width,
        frame.height,
        target_w,
        target_h,
    ))
}

/// Converts 4-byte length-prefixed AVCC NAL units (standard inside MP4 `mdat`)
/// into Annex-B `00 00 00 01` start-code format expected by OpenH264.
fn avcc_to_annex_b(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 16);
    let mut pos = 0usize;
    while pos + 4 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        pos += 4;
        if len == 0 || pos + len > bytes.len() {
            // Fallback: maybe input is already Annex-B
            if out.is_empty() {
                return bytes.to_vec();
            }
            break;
        }
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(&bytes[pos..pos + len]);
        pos += len;
    }
    if out.is_empty() {
        bytes.to_vec()
    } else {
        out
    }
}

fn resize_rgba_nearest(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let mut out = vec![0u8; (dw * dh * 4) as usize];
    for y in 0..dh {
        let sy = ((y as u64 * sh as u64) / dh.max(1) as u64).min(sh.saturating_sub(1) as u64) as u32;
        for x in 0..dw {
            let sx = ((x as u64 * sw as u64) / dw.max(1) as u64).min(sw.saturating_sub(1) as u64) as u32;
            let si = ((sy * sw + sx) * 4) as usize;
            let di = ((y * dw + x) * 4) as usize;
            out[di..di + 4].copy_from_slice(&src[si..si + 4]);
        }
    }
    out
}
