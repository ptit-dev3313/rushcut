use crossbeam_channel::{unbounded, Receiver, Sender};
use rushcut_render::decode_audio_to_stereo_48k;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use uuid::Uuid;

/// Peaks stored per second of audio.
pub const PEAKS_PER_SEC: usize = 50;

/// Real waveform peaks for audio clips, decoded once per asset on a background thread.
pub struct WaveformCache {
    peaks: HashMap<Uuid, Option<Arc<Vec<f32>>>>,
    req_tx: Sender<(Uuid, PathBuf)>,
    res_rx: Receiver<(Uuid, Vec<f32>)>,
}

impl WaveformCache {
    pub fn spawn(ctx: egui::Context) -> Self {
        let (req_tx, req_rx) = unbounded::<(Uuid, PathBuf)>();
        let (res_tx, res_rx) = unbounded();
        thread::spawn(move || {
            while let Ok((id, path)) = req_rx.recv() {
                let pcm = decode_audio_to_stereo_48k(&path).unwrap_or_default();
                if res_tx.send((id, peaks_of(&pcm))).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self {
            peaks: HashMap::new(),
            req_tx,
            res_rx,
        }
    }

    pub fn poll(&mut self) {
        while let Ok((id, peaks)) = self.res_rx.try_recv() {
            self.peaks.insert(id, Some(Arc::new(peaks)));
        }
    }

    pub fn get(&mut self, id: Uuid, path: &std::path::Path) -> Option<Arc<Vec<f32>>> {
        if let Some(p) = self.peaks.get(&id) {
            return p.clone();
        }
        self.peaks.insert(id, None);
        let _ = self.req_tx.send((id, path.to_path_buf()));
        None
    }

    pub fn clear(&mut self) {
        self.peaks.clear();
    }
}

fn peaks_of(pcm_stereo: &[f32]) -> Vec<f32> {
    pcm_stereo
        .chunks(48_000 / PEAKS_PER_SEC * 2)
        .map(|c| c.iter().fold(0.0f32, |m, s| m.max(s.abs())).min(1.0))
        .collect()
}
