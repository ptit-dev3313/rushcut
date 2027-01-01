use anyhow::{anyhow, Result};
use mp4::{Mp4Reader, Mp4Track, TrackType};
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

/// Reads the size, length and tracks of an MP4 or audio file.
pub fn probe_media(path: &Path) -> Result<MediaProbeInfo> {
    if let Ok(file) = File::open(path) {
        if let Ok(size) = file.metadata().map(|m| m.len()) {
            let reader = BufReader::new(file);
            if let Ok(mp4) = Mp4Reader::read_header(reader, size) {
                let mut width = 0u32;
                let mut height = 0u32;
                let mut fps = 30.0f32;
                let mut has_video = false;
                let mut has_audio = false;
                let mut longest_track = 0.0f64;

                for track in mp4.tracks().values() {
                    let td = track.duration().as_secs_f64();
                    match track.track_type() {
                        Ok(TrackType::Video) => {
                            has_video = true;
                            width = track.width() as u32;
                            height = track.height() as u32;
                            let count = track.sample_count();
                            if td > 0.01 && count > 0 {
                                fps = (count as f64 / td) as f32;
                            }
                        }
                        Ok(TrackType::Audio) => has_audio = true,
                        _ => continue,
                    }
                    longest_track = longest_track.max(td);
                }
                // Tracks can hold silence that isn't played, so they only count when the file
                // doesn't say how long it is.
                let duration_sec = match mp4.duration().as_secs_f64() {
                    0.0 => longest_track,
                    total => total,
                };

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

/// Fast MP4 H.264 video stream decoder with O(log N) keyframe seeking
/// and zero-overhead forward frame stepping.
pub struct Mp4VideoStream {
    reader: Mp4Reader<BufReader<File>>,
    track_id: u32,
    sample_count: u32,
    timescale: u32,
    /// Pre-indexed `(sample_id, start_time, is_sync)` for instant seeking without re-reading disk.
    sample_index: Vec<(u32, u64, bool)>,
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
        let mut reader = Mp4Reader::read_header(BufReader::new(file), size)
            .map_err(|e| anyhow!("MP4 header read failed: {}", e))?;

        let (track_id, sample_count, timescale, sps_pps_annex_b, mut sample_index) = {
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
                index_samples(track),
            )
        };

        // Fragmented files spread that list over the whole file.
        if sample_index.is_empty() {
            for sid in 1..=sample_count {
                if let Ok(Some(s)) = reader.read_sample(track_id, sid) {
                    sample_index.push((sid, s.start_time, s.is_sync));
                }
            }
        }

        let mut decoder = H264Decoder::new()
            .map_err(|e| anyhow!("Failed to initialize OpenH264 decoder: {}", e))?;
        if !sps_pps_annex_b.is_empty() {
            let _ = decoder.decode(&sps_pps_annex_b);
        }

        Ok(Self {
            reader,
            track_id,
            sample_count,
            timescale,
            sample_index,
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
        if self.sample_index.is_empty() {
            return Err(anyhow!("MP4 video track has no samples"));
        }

        // Binary search for target sample in O(log N)
        let pos = self
            .sample_index
            .partition_point(|&(_, ts, _)| ts < target_ts)
            .min(self.sample_index.len() - 1);
        let target_sample = self.sample_index[pos].0;

        // Walk backward to nearest sync keyframe
        let mut sync_pos = pos;
        while sync_pos > 0 && !self.sample_index[sync_pos].2 {
            sync_pos -= 1;
        }
        let last_sync = self.sample_index[sync_pos].0;

        // Fast path: if we are already past `last_sync` and before `target_sample`, just decode forward!
        if self.next_sample_id > last_sync && self.next_sample_id <= target_sample + 1 {
            for sid in self.next_sample_id..=target_sample {
                self.decode_sample(sid)?;
            }
            self.next_sample_id = target_sample + 1;
        } else {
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
        }

        self.last_frame
            .clone()
            .ok_or_else(|| anyhow!("No video frame decoded at {:.2}s", target_sec))
    }

    /// Fast sequential advance for playback & export: decodes forward without seeking.
    pub fn frame_at_or_advance(&mut self, target_sec: f64) -> Option<DecodedRgba> {
        if self.last_pts_sec < 0.0 || target_sec < self.last_pts_sec - 0.02 || target_sec > self.last_pts_sec + 1.5 {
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

/// Lists `(sample_id, start_time, is_sync)` from the file's index, without reading the video.
/// Empty for fragmented files.
fn index_samples(track: &Mp4Track) -> Vec<(u32, u64, bool)> {
    let table = &track.trak.mdia.minf.stbl;
    // No list of keyframes means that every frame is one.
    let keyframes = table.stss.as_ref().map(|s| s.entries.as_slice());
    let mut next_keyframe = 0;
    let mut samples = Vec::with_capacity(track.sample_count() as usize);
    let mut start = 0u64;
    let durations = table
        .stts
        .entries
        .iter()
        .flat_map(|e| std::iter::repeat(e.sample_delta).take(e.sample_count as usize));
    for (id, duration) in (1..=track.sample_count()).zip(durations) {
        let is_sync = keyframes.map_or(true, |k| k.get(next_keyframe) == Some(&id));
        next_keyframe += is_sync as usize;
        samples.push((id, start, is_sync));
        start += duration as u64;
    }
    samples
}

/// Convenience one-shot frame extractor scaled to `(target_w, target_h)`.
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

/// Fast nearest-neighbor RGBA downscaler for real-time preview.
pub fn resize_rgba_nearest(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    if sw == dw && sh == dh {
        return src.to_vec();
    }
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

fn avcc_to_annex_b(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 16);
    let mut pos = 0usize;
    while pos + 4 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        pos += 4;
        if len == 0 || pos + len > bytes.len() {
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
