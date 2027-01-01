use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream};
use crossbeam_channel::{bounded, Sender};
use hound::{SampleFormat as WavSampleFormat, WavSpec, WavWriter};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDeviceInfo {
    pub name: String,
    pub is_default: bool,
    pub is_loopback: bool,
}

#[derive(Clone, Default)]
pub struct AudioLevelMeter {
    rms_bits: Arc<AtomicU32>,
}

impl AudioLevelMeter {
    pub fn set(&self, level: f32) {
        self.rms_bits.store(level.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn get(&self) -> f32 {
        f32::from_bits(self.rms_bits.load(Ordering::Relaxed))
    }
}

/// Use this instead of `cpal::default_host`. cpal keeps one global Windows audio object, which
/// is gone once the thread that first used it ends, and the next use then crashes. This keeps
/// COM, and so that object, loaded for as long as the process runs.
pub fn audio_host() -> cpal::Host {
    #[cfg(windows)]
    {
        static KEEP_COM: std::sync::Once = std::sync::Once::new();
        KEEP_COM.call_once(|| {
            if let Err(e) = unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() } {
                tracing::warn!("Could not keep COM loaded: {e}");
            }
        });
    }
    cpal::default_host()
}

pub fn list_input_devices() -> Vec<AudioDeviceInfo> {
    let host = audio_host();
    let default_name = host
        .default_input_device()
        .and_then(|d| d.name().ok())
        .unwrap_or_default();

    let mut out = Vec::new();
    if let Ok(devices) = host.input_devices() {
        for dev in devices {
            if let Ok(name) = dev.name() {
                let is_default = name == default_name;
                out.push(AudioDeviceInfo {
                    name,
                    is_default,
                    is_loopback: false,
                });
            }
        }
    }
    out
}

/// Lists Windows WASAPI output devices that can be captured via loopback (system audio).
pub fn list_loopback_devices() -> Vec<AudioDeviceInfo> {
    let host = audio_host();
    let default_name = host
        .default_output_device()
        .and_then(|d| d.name().ok())
        .unwrap_or_default();

    let mut out = Vec::new();
    if let Ok(devices) = host.output_devices() {
        for dev in devices {
            if let Ok(name) = dev.name() {
                let is_default = name == default_name;
                out.push(AudioDeviceInfo {
                    name,
                    is_default,
                    is_loopback: true,
                });
            }
        }
    }
    out
}

/// Non-blocking real-time audio recorder writing WAV via a dedicated writer thread.
pub struct AudioRecorder {
    _stream: Stream,
    stop_flag: Arc<AtomicBool>,
    writer_handle: Option<JoinHandle<Result<()>>>,
    output_path: PathBuf,
    meter: AudioLevelMeter,
}

impl AudioRecorder {
    /// Starts recording either a microphone (`is_loopback = false`) or system audio (`is_loopback = true`).
    pub fn start(
        device_name: Option<&str>,
        is_loopback: bool,
        output_path: &Path,
        meter: AudioLevelMeter,
    ) -> Result<Self> {
        let host = audio_host();

        let device = if is_loopback {
            match device_name {
                Some(target) => host
                    .output_devices()?
                    .find(|d| d.name().ok().as_deref() == Some(target))
                    .or_else(|| host.default_output_device()),
                None => host.default_output_device(),
            }
            .ok_or_else(|| anyhow!("No system audio output device found for loopback capture"))?
        } else {
            match device_name {
                Some(target) => host
                    .input_devices()?
                    .find(|d| d.name().ok().as_deref() == Some(target))
                    .or_else(|| host.default_input_device()),
                None => host.default_input_device(),
            }
            .ok_or_else(|| anyhow!("No microphone input device found"))?
        };

        let config = if is_loopback {
            device.default_output_config()?
        } else {
            device.default_input_config()?
        };

        let sample_rate = config.sample_rate().0;
        let channels = config.channels();
        let sample_format = config.sample_format();

        if let Some(parent) = output_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let spec = WavSpec {
            channels,
            sample_rate,
            bits_per_sample: 16,
            sample_format: WavSampleFormat::Int,
        };

        let (tx, rx) = bounded::<Vec<i16>>(256);
        let out_path = output_path.to_path_buf();
        let stop_flag = Arc::new(AtomicBool::new(false));

        let writer_handle = thread::spawn(move || -> Result<()> {
            let mut writer = WavWriter::create(&out_path, spec)?;
            while let Ok(samples) = rx.recv() {
                for s in samples {
                    writer.write_sample(s)?;
                }
            }
            writer.finalize()?;
            Ok(())
        });

        let err_fn = |err| {
            tracing::error!("Audio capture stream error: {}", err);
        };

        let stream_config: cpal::StreamConfig = config.into();
        let stop_cb = stop_flag.clone();
        let meter_cb = meter.clone();

        let stream = match sample_format {
            SampleFormat::F32 => device.build_input_stream(
                &stream_config,
                move |data: &[f32], _| {
                    if stop_cb.load(Ordering::Relaxed) {
                        return;
                    }
                    push_f32_samples(data, &tx, &meter_cb);
                },
                err_fn,
                None,
            )?,
            SampleFormat::I16 => device.build_input_stream(
                &stream_config,
                move |data: &[i16], _| {
                    if stop_cb.load(Ordering::Relaxed) {
                        return;
                    }
                    push_i16_samples(data, &tx, &meter_cb);
                },
                err_fn,
                None,
            )?,
            SampleFormat::U16 => device.build_input_stream(
                &stream_config,
                move |data: &[u16], _| {
                    if stop_cb.load(Ordering::Relaxed) {
                        return;
                    }
                    let mut buf = Vec::with_capacity(data.len());
                    let mut sum_sq = 0.0f64;
                    for &s in data {
                        let v = (s as i32 - 32768) as i16;
                        buf.push(v);
                        let f = v as f64 / 32768.0;
                        sum_sq += f * f;
                    }
                    let rms = (sum_sq / data.len().max(1) as f64).sqrt() as f32;
                    meter_cb.set((rms * 2.5).min(1.0));
                    let _ = tx.try_send(buf);
                },
                err_fn,
                None,
            )?,
            other => return Err(anyhow!("Unsupported audio sample format: {:?}", other)),
        };

        stream.play()?;

        Ok(Self {
            _stream: stream,
            stop_flag,
            writer_handle: Some(writer_handle),
            output_path: output_path.to_path_buf(),
            meter,
        })
    }

    pub fn stop(mut self) -> Result<PathBuf> {
        self.stop_flag.store(true, Ordering::SeqCst);
        self.meter.set(0.0);
        // Dropping `_stream` closes the Sender `tx`, allowing writer thread to finalize cleanly.
        drop(self._stream);
        if let Some(handle) = self.writer_handle.take() {
            handle
                .join()
                .map_err(|_| anyhow!("Audio writer thread panicked"))??;
        }
        Ok(self.output_path)
    }
}

fn push_f32_samples(data: &[f32], tx: &Sender<Vec<i16>>, meter: &AudioLevelMeter) {
    let mut buf = Vec::with_capacity(data.len());
    let mut sum_sq = 0.0f64;
    for &s in data {
        let clamped = s.clamp(-1.0, 1.0);
        sum_sq += (clamped as f64) * (clamped as f64);
        buf.push((clamped * 32767.0) as i16);
    }
    let rms = (sum_sq / data.len().max(1) as f64).sqrt() as f32;
    meter.set((rms * 2.8).min(1.0));
    let _ = tx.try_send(buf);
}

fn push_i16_samples(data: &[i16], tx: &Sender<Vec<i16>>, meter: &AudioLevelMeter) {
    let mut sum_sq = 0.0f64;
    for &s in data {
        let f = s as f64 / 32768.0;
        sum_sq += f * f;
    }
    let rms = (sum_sq / data.len().max(1) as f64).sqrt() as f32;
    meter.set((rms * 2.8).min(1.0));
    let _ = tx.try_send(data.to_vec());
}
