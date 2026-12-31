use anyhow::Result;
use hound::{SampleFormat, WavSpec, WavWriter};
use rushcut_codec::decode_audio_to_stereo_48k;
use rushcut_core::{AudioTrackKind, Project};
use std::collections::HashMap;
use std::path::Path;
use uuid::Uuid;

pub const MASTER_SAMPLE_RATE: u32 = 48_000;

/// Mixes all timeline audio tracks (Video clip audio + System Audio + Mic + Voiceover + Music)
/// into interleaved stereo f32 at 48 kHz using 100% pure Rust decoders (hound + Symphonia),
/// including automatic voiceover ducking and soft limiting.
pub fn mix_timeline_to_pcm(project: &Project) -> Result<Vec<f32>> {
    let total_sec = project.timeline.total_duration_sec();
    if total_sec <= 0.01 {
        return Ok(Vec::new());
    }

    let total_frames = (total_sec * MASTER_SAMPLE_RATE as f64).ceil() as usize;
    let mut master = vec![0.0f32; total_frames * 2];

    // Cache decoded asset PCM to avoid decoding the same file multiple times after razor cuts!
    let mut cache: HashMap<Uuid, Vec<f32>> = HashMap::new();

    // 1. Identify voiceover active mask for automatic ducking of System/Music tracks
    let mut duck_envelope = vec![1.0f32; total_frames];
    for clip in &project.timeline.audio_clips {
        if clip.muted || !clip.duck_other_tracks {
            continue;
        }
        let s = (clip.timeline_start_sec * MASTER_SAMPLE_RATE as f64) as usize;
        let e = (clip.timeline_end_sec() * MASTER_SAMPLE_RATE as f64) as usize;
        for f in s.min(total_frames)..e.min(total_frames) {
            duck_envelope[f] = 0.28;
        }
    }

    // 2. Mix original video clip audio (for imported MP4s that have embedded audio)
    for clip in &project.timeline.video_clips {
        if clip.muted || clip.volume <= 0.001 {
            continue;
        }
        let Some(asset) = project.asset(clip.asset_id) else {
            continue;
        };
        let pcm = get_or_decode_audio(&mut cache, asset.id, &asset.path);
        if pcm.is_empty() {
            continue;
        }
        mix_segment(
            &mut master,
            pcm,
            clip.timeline_start_sec,
            clip.source_in_sec,
            clip.duration_sec,
            clip.volume,
            0.01,
            0.02,
            Some(&duck_envelope),
        );
    }

    // 3. Mix all dedicated audio tracks (System, Mic, Voiceover, Music)
    for clip in &project.timeline.audio_clips {
        if clip.muted || clip.volume <= 0.001 {
            continue;
        }
        let Some(asset) = project.asset(clip.asset_id) else {
            continue;
        };
        let pcm = get_or_decode_audio(&mut cache, asset.id, &asset.path);
        if pcm.is_empty() {
            continue;
        }
        let apply_ducking = matches!(
            clip.track,
            AudioTrackKind::SystemAudio | AudioTrackKind::Music
        );
        mix_segment(
            &mut master,
            pcm,
            clip.timeline_start_sec,
            clip.source_in_sec,
            clip.duration_sec,
            clip.volume,
            clip.fade_in_sec,
            clip.fade_out_sec,
            if apply_ducking {
                Some(&duck_envelope)
            } else {
                None
            },
        );
    }

    // 4. Master bus soft limiter (prevents clipping distortion when stacking tracks)
    for sample in &mut master {
        if sample.abs() > 0.92 {
            *sample = sample.tanh();
        }
    }

    Ok(master)
}

pub fn write_pcm_to_wav(pcm_stereo_f32: &[f32], path: &Path) -> Result<()> {
    let spec = WavSpec {
        channels: 2,
        sample_rate: MASTER_SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    let mut writer = WavWriter::create(path, spec)?;
    for &s in pcm_stereo_f32 {
        let clamped = s.clamp(-1.0, 1.0);
        writer.write_sample((clamped * 32767.0) as i16)?;
    }
    writer.finalize()?;
    Ok(())
}

fn get_or_decode_audio<'a>(
    cache: &'a mut HashMap<Uuid, Vec<f32>>,
    asset_id: Uuid,
    path: &Path,
) -> &'a [f32] {
    cache
        .entry(asset_id)
        .or_insert_with(|| decode_audio_to_stereo_48k(path).unwrap_or_default())
}

#[allow(clippy::too_many_arguments)]
fn mix_segment(
    master: &mut [f32],
    src: &[f32],
    timeline_start_sec: f64,
    source_in_sec: f64,
    duration_sec: f64,
    volume: f32,
    fade_in_sec: f64,
    fade_out_sec: f64,
    duck_envelope: Option<&[f32]>,
) {
    let master_frames = master.len() / 2;
    let src_frames = src.len() / 2;

    let dst_start = (timeline_start_sec * MASTER_SAMPLE_RATE as f64).round() as usize;
    let src_start = (source_in_sec * MASTER_SAMPLE_RATE as f64).round() as usize;
    let seg_frames = (duration_sec * MASTER_SAMPLE_RATE as f64).round() as usize;

    let fade_in_frames = (fade_in_sec * MASTER_SAMPLE_RATE as f64) as usize;
    let fade_out_frames = (fade_out_sec * MASTER_SAMPLE_RATE as f64) as usize;

    for i in 0..seg_frames {
        let df = dst_start + i;
        let sf = src_start + i;
        if df >= master_frames || sf >= src_frames {
            break;
        }
        let mut gain = volume;
        if fade_in_frames > 0 && i < fade_in_frames {
            gain *= i as f32 / fade_in_frames as f32;
        }
        if fade_out_frames > 0 && i + fade_out_frames > seg_frames {
            gain *= (seg_frames - i) as f32 / fade_out_frames as f32;
        }
        if let Some(duck) = duck_envelope {
            gain *= duck[df];
        }

        master[df * 2] += src[sf * 2] * gain;
        master[df * 2 + 1] += src[sf * 2 + 1] * gain;
    }
}
