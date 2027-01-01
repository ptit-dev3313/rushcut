use anyhow::{anyhow, Result};
use hound::{SampleFormat, WavReader};
use std::fs::File;
use std::path::Path;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error as SymphError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

pub const TARGET_SAMPLE_RATE: u32 = 48_000;

/// Decodes ANY supported audio or video file (WAV, MP3, AAC, M4A, MP4, FLAC, OGG, AIFF)
/// into interleaved stereo `f32` PCM at 48 kHz.
pub fn decode_audio_to_stereo_48k(path: &Path) -> Result<Vec<f32>> {
    // Fast direct WAV path
    if path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("wav"))
        .unwrap_or(false)
    {
        if let Ok(samples) = decode_wav_stereo_48k(path) {
            return Ok(samples);
        }
    }

    decode_with_symphonia(path)
}

fn decode_wav_stereo_48k(path: &Path) -> Result<Vec<f32>> {
    let mut reader = WavReader::open(path)?;
    let spec = reader.spec();
    let raw: Vec<f32> = match spec.sample_format {
        SampleFormat::Float => reader.samples::<f32>().filter_map(Result::ok).collect(),
        SampleFormat::Int => {
            let max_val = ((1i64 << (spec.bits_per_sample.saturating_sub(1))) as f32).max(1.0);
            reader
                .samples::<i32>()
                .filter_map(Result::ok)
                .map(|s| s as f32 / max_val)
                .collect()
        }
    };

    let ch = spec.channels.max(1) as usize;
    let stereo = to_stereo(&raw, ch);
    Ok(resample_stereo(&stereo, spec.sample_rate, TARGET_SAMPLE_RATE))
}

fn decode_with_symphonia(path: &Path) -> Result<Vec<f32>> {
    let file = File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe().format(
        &hint,
        mss,
        &FormatOptions::default(),
        &MetadataOptions::default(),
    )?;

    let mut format = probed.format;
    // In a video, the first track is usually the picture.
    let codecs = symphonia::default::get_codecs();
    let track = format
        .tracks()
        .iter()
        .find(|t| codecs.get_codec(t.codec_params.codec).is_some())
        .ok_or_else(|| anyhow!("No audio track found in {:?}", path))?;

    let track_id = track.id;
    let sample_rate = track
        .codec_params
        .sample_rate
        .unwrap_or(TARGET_SAMPLE_RATE);
    let channels = track
        .codec_params
        .channels
        .map(|c| c.count())
        .unwrap_or(2)
        .max(1);

    let mut decoder = codecs.make(&track.codec_params, &DecoderOptions::default())?;

    let mut interleaved_raw = Vec::<f32>::new();
    let mut sample_buf: Option<SampleBuffer<f32>> = None;

    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphError::IoError(_)) | Err(SymphError::ResetRequired) => break,
            Err(_) => break,
        };
        if packet.track_id() != track_id {
            continue;
        }

        match decoder.decode(&packet) {
            Ok(decoded) => {
                let spec = *decoded.spec();
                let frames = decoded.frames() as u64;
                let buf = sample_buf.get_or_insert_with(|| SampleBuffer::<f32>::new(frames, spec));
                if buf.capacity() < decoded.frames() * spec.channels.count() {
                    *buf = SampleBuffer::<f32>::new(frames, spec);
                }
                buf.copy_interleaved_ref(decoded);
                interleaved_raw.extend_from_slice(buf.samples());
            }
            Err(SymphError::DecodeError(_)) => continue,
            Err(_) => break,
        }
    }

    let skipped = (silence_before_sound(path) * sample_rate as f64).round() as usize * channels;
    let stereo = to_stereo(&interleaved_raw[skipped.min(interleaved_raw.len())..], channels);
    Ok(resample_stereo(&stereo, sample_rate, TARGET_SAMPLE_RATE))
}

/// Seconds of silence that AAC encoders put first and that an MP4 file says to skip. Symphonia
/// doesn't, which would make the sound late on the picture.
fn silence_before_sound(path: &Path) -> f64 {
    let find = || {
        let mp4 = mp4::read_mp4(File::open(path).ok()?).ok()?;
        let track = mp4
            .tracks()
            .values()
            .find(|t| matches!(t.track_type(), Ok(mp4::TrackType::Audio)))?;
        let edits = track.trak.edts.as_ref()?.elst.as_ref()?;
        // Several entries describe an actual edit, not the encoder's silence.
        let [edit] = edits.entries.as_slice() else {
            return None;
        };
        Some(edit.media_time as f64 / track.timescale().max(1) as f64)
    };
    // The encoder's silence lasts well under a second.
    find().filter(|s| *s < 1.0).unwrap_or(0.0)
}

fn to_stereo(raw: &[f32], ch: usize) -> Vec<f32> {
    if ch == 2 {
        return raw.to_vec();
    }
    let frames = raw.len() / ch.max(1);
    let mut out = Vec::with_capacity(frames * 2);
    for f in 0..frames {
        let base = f * ch;
        let l = raw[base];
        let r = if ch > 1 { raw[base + 1] } else { l };
        out.push(l);
        out.push(r);
    }
    out
}

fn resample_stereo(stereo: &[f32], src_rate: u32, dst_rate: u32) -> Vec<f32> {
    let src_frames = stereo.len() / 2;
    if src_rate == dst_rate || src_frames == 0 || src_rate == 0 {
        return stereo.to_vec();
    }
    let ratio = src_rate as f64 / dst_rate as f64;
    let dst_frames = ((src_frames as f64) / ratio).ceil() as usize;
    let mut out = Vec::with_capacity(dst_frames * 2);
    for df in 0..dst_frames {
        let pos = df as f64 * ratio;
        let idx = (pos as usize).min(src_frames.saturating_sub(1));
        let next = (idx + 1).min(src_frames.saturating_sub(1));
        let frac = (pos - idx as f64) as f32;

        let l = stereo[idx * 2] * (1.0 - frac) + stereo[next * 2] * frac;
        let r = stereo[idx * 2 + 1] * (1.0 - frac) + stereo[next * 2 + 1] * frac;
        out.push(l);
        out.push(r);
    }
    out
}
