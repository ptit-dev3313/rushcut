use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream};
use rushcut_render::MASTER_SAMPLE_RATE;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Lightweight real-time stereo audio player for timeline preview playback.
pub struct TimelineAudioPlayer {
    _stream: Stream,
    cursor_frame: Arc<AtomicUsize>,
    total_frames: usize,
}

impl TimelineAudioPlayer {
    pub fn play_from(pcm_stereo_48k: Arc<Vec<f32>>, start_sec: f64) -> Result<Self> {
        let host = rushcut_capture::audio_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| anyhow!("No audio output device available"))?;
        let config = device.default_output_config()?;
        let out_rate = config.sample_rate().0;
        let out_ch = config.channels().max(1) as usize;
        let sample_format = config.sample_format();

        let total_frames = pcm_stereo_48k.len() / 2;
        let start_frame = ((start_sec.max(0.0) * MASTER_SAMPLE_RATE as f64) as usize).min(total_frames);
        let cursor_frame = Arc::new(AtomicUsize::new(start_frame));
        let cursor_cb = cursor_frame.clone();

        let ratio = MASTER_SAMPLE_RATE as f64 / out_rate.max(1) as f64;
        let mut frac_pos = start_frame as f64;

        let err_fn = |err| tracing::warn!("Audio playback stream error: {}", err);
        let stream_config: cpal::StreamConfig = config.into();

        let stream = match sample_format {
            SampleFormat::F32 => {
                let pcm = pcm_stereo_48k.clone();
                device.build_output_stream(
                    &stream_config,
                    move |out: &mut [f32], _| {
                        for frame in out.chunks_mut(out_ch) {
                            let idx = frac_pos as usize;
                            if idx < total_frames {
                                let l = pcm[idx * 2];
                                let r = pcm[idx * 2 + 1];
                                if out_ch == 1 {
                                    frame[0] = (l + r) * 0.5;
                                } else {
                                    frame[0] = l;
                                    frame[1] = r;
                                    for ch in frame.iter_mut().skip(2) {
                                        *ch = 0.0;
                                    }
                                }
                                frac_pos += ratio;
                            } else {
                                for s in frame.iter_mut() {
                                    *s = 0.0;
                                }
                            }
                        }
                        cursor_cb.store((frac_pos as usize).min(total_frames), Ordering::Relaxed);
                    },
                    err_fn,
                    None,
                )?
            }
            SampleFormat::I16 => {
                let pcm = pcm_stereo_48k.clone();
                device.build_output_stream(
                    &stream_config,
                    move |out: &mut [i16], _| {
                        for frame in out.chunks_mut(out_ch) {
                            let idx = frac_pos as usize;
                            if idx < total_frames {
                                let l = (pcm[idx * 2].clamp(-1.0, 1.0) * 32767.0) as i16;
                                let r = (pcm[idx * 2 + 1].clamp(-1.0, 1.0) * 32767.0) as i16;
                                if out_ch == 1 {
                                    frame[0] = ((l as i32 + r as i32) / 2) as i16;
                                } else {
                                    frame[0] = l;
                                    frame[1] = r;
                                    for ch in frame.iter_mut().skip(2) {
                                        *ch = 0;
                                    }
                                }
                                frac_pos += ratio;
                            } else {
                                for s in frame.iter_mut() {
                                    *s = 0;
                                }
                            }
                        }
                        cursor_cb.store((frac_pos as usize).min(total_frames), Ordering::Relaxed);
                    },
                    err_fn,
                    None,
                )?
            }
            other => return Err(anyhow!("Unsupported output sample format: {:?}", other)),
        };

        stream.play()?;
        Ok(Self {
            _stream: stream,
            cursor_frame,
            total_frames,
        })
    }

    pub fn current_time_sec(&self) -> f64 {
        self.cursor_frame.load(Ordering::Relaxed) as f64 / MASTER_SAMPLE_RATE as f64
    }

    pub fn is_finished(&self) -> bool {
        self.cursor_frame.load(Ordering::Relaxed) >= self.total_frames
    }
}
