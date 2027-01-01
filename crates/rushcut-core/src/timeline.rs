use crate::zoom::ZoomSegment;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoClip {
    pub id: Uuid,
    pub asset_id: Uuid,
    pub name: String,
    pub timeline_start_sec: f64,
    pub source_in_sec: f64,
    pub duration_sec: f64,
    pub speed: f32,
    pub volume: f32,
    pub muted: bool,
}

impl VideoClip {
    pub fn timeline_end_sec(&self) -> f64 {
        self.timeline_start_sec + self.duration_sec
    }

    pub fn source_time_at(&self, timeline_sec: f64) -> Option<f64> {
        if timeline_sec < self.timeline_start_sec || timeline_sec >= self.timeline_end_sec() {
            return None;
        }
        let local = timeline_sec - self.timeline_start_sec;
        Some(self.source_in_sec + local * (self.speed.max(0.1) as f64))
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum AudioTrackKind {
    SystemAudio,
    Microphone,
    Voiceover,
    Music,
}

impl AudioTrackKind {
    pub fn label(self) -> &'static str {
        match self {
            AudioTrackKind::SystemAudio => "System Audio",
            AudioTrackKind::Microphone => "Microphone",
            AudioTrackKind::Voiceover => "Voiceover / Overdub",
            AudioTrackKind::Music => "Music / SFX",
        }
    }

    pub fn track_index(self) -> usize {
        match self {
            AudioTrackKind::SystemAudio => 0,
            AudioTrackKind::Microphone => 1,
            AudioTrackKind::Voiceover => 2,
            AudioTrackKind::Music => 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioClip {
    pub id: Uuid,
    pub asset_id: Uuid,
    pub name: String,
    pub track: AudioTrackKind,
    pub timeline_start_sec: f64,
    pub source_in_sec: f64,
    pub duration_sec: f64,
    pub volume: f32,
    pub muted: bool,
    pub fade_in_sec: f64,
    pub fade_out_sec: f64,
    /// When true (e.g. for Voiceover), automatically lowers System/Music audio while speaking.
    pub duck_other_tracks: bool,
}

impl AudioClip {
    pub fn timeline_end_sec(&self) -> f64 {
        self.timeline_start_sec + self.duration_sec
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Timeline {
    pub video_clips: Vec<VideoClip>,
    pub audio_clips: Vec<AudioClip>,
    pub zoom_segments: Vec<ZoomSegment>,
}

impl Timeline {
    pub fn total_duration_sec(&self) -> f64 {
        let v_end = self
            .video_clips
            .iter()
            .map(|c| c.timeline_end_sec())
            .fold(0.0f64, f64::max);
        let a_end = self
            .audio_clips
            .iter()
            .map(|c| c.timeline_end_sec())
            .fold(0.0f64, f64::max);
        v_end.max(a_end)
    }

    /// Appends a video rush at the end of the video track, returning its timeline start time.
    pub fn append_video_clip(&mut self, asset_id: Uuid, name: String, duration_sec: f64) -> (Uuid, f64) {
        let start = self
            .video_clips
            .iter()
            .map(|c| c.timeline_end_sec())
            .fold(0.0f64, f64::max);
        let id = Uuid::new_v4();
        self.video_clips.push(VideoClip {
            id,
            asset_id,
            name,
            timeline_start_sec: start,
            source_in_sec: 0.0,
            duration_sec: duration_sec.max(0.1),
            speed: 1.0,
            volume: 1.0,
            muted: false,
        });
        (id, start)
    }

    pub fn add_audio_clip(
        &mut self,
        asset_id: Uuid,
        name: String,
        track: AudioTrackKind,
        timeline_start_sec: f64,
        duration_sec: f64,
    ) -> Uuid {
        let id = Uuid::new_v4();
        let duck = matches!(track, AudioTrackKind::Voiceover);
        self.audio_clips.push(AudioClip {
            id,
            asset_id,
            name,
            track,
            timeline_start_sec: timeline_start_sec.max(0.0),
            source_in_sec: 0.0,
            duration_sec: duration_sec.max(0.1),
            volume: 1.0,
            muted: false,
            fade_in_sec: 0.02,
            fade_out_sec: 0.05,
            duck_other_tracks: duck,
        });
        id
    }

    /// Razor-cuts the video clip (and any aligned audio clips if `cut_audio` is true) at `time_sec`.
    pub fn split_at(&mut self, time_sec: f64, cut_audio: bool) -> bool {
        let mut did_split = false;

        if let Some(idx) = self
            .video_clips
            .iter()
            .position(|c| time_sec > c.timeline_start_sec + 0.05 && time_sec < c.timeline_end_sec() - 0.05)
        {
            let orig = self.video_clips[idx].clone();
            let left_dur = time_sec - orig.timeline_start_sec;
            let right_dur = orig.duration_sec - left_dur;

            self.video_clips[idx].duration_sec = left_dur;

            let right = VideoClip {
                id: Uuid::new_v4(),
                asset_id: orig.asset_id,
                name: format!("{} (2)", orig.name),
                timeline_start_sec: time_sec,
                source_in_sec: orig.source_in_sec + left_dur * (orig.speed as f64),
                duration_sec: right_dur,
                speed: orig.speed,
                volume: orig.volume,
                muted: orig.muted,
            };
            self.video_clips.insert(idx + 1, right);
            did_split = true;
        }

        if cut_audio {
            let mut new_audio = Vec::new();
            for clip in &mut self.audio_clips {
                if time_sec > clip.timeline_start_sec + 0.05 && time_sec < clip.timeline_end_sec() - 0.05 {
                    let left_dur = time_sec - clip.timeline_start_sec;
                    let right_dur = clip.duration_sec - left_dur;
                    let right = AudioClip {
                        id: Uuid::new_v4(),
                        asset_id: clip.asset_id,
                        name: format!("{} (2)", clip.name),
                        track: clip.track,
                        timeline_start_sec: time_sec,
                        source_in_sec: clip.source_in_sec + left_dur,
                        duration_sec: right_dur,
                        volume: clip.volume,
                        muted: clip.muted,
                        fade_in_sec: 0.01,
                        fade_out_sec: clip.fade_out_sec,
                        duck_other_tracks: clip.duck_other_tracks,
                    };
                    clip.duration_sec = left_dur;
                    clip.fade_out_sec = 0.01;
                    new_audio.push(right);
                    did_split = true;
                }
            }
            self.audio_clips.extend(new_audio);
        }

        did_split
    }

    /// Deletes a video clip. If `ripple` is true, shifts all subsequent clips & zooms left to close the gap!
    pub fn delete_video_clip(&mut self, clip_id: Uuid, ripple: bool) -> bool {
        let Some(idx) = self.video_clips.iter().position(|c| c.id == clip_id) else {
            return false;
        };
        let removed = self.video_clips.remove(idx);
        if ripple {
            let gap = removed.duration_sec;
            let pivot = removed.timeline_start_sec;
            for clip in &mut self.video_clips {
                if clip.timeline_start_sec >= pivot {
                    clip.timeline_start_sec = (clip.timeline_start_sec - gap).max(0.0);
                }
            }
            for z in &mut self.zoom_segments {
                if z.start_sec >= pivot {
                    z.start_sec = (z.start_sec - gap).max(0.0);
                    z.end_sec = (z.end_sec - gap).max(z.start_sec + 0.2);
                }
            }
        }
        true
    }

    pub fn delete_audio_clip(&mut self, clip_id: Uuid) -> bool {
        if let Some(idx) = self.audio_clips.iter().position(|c| c.id == clip_id) {
            self.audio_clips.remove(idx);
            true
        } else {
            false
        }
    }

    pub fn delete_zoom(&mut self, zoom_id: Uuid) -> bool {
        if let Some(idx) = self.zoom_segments.iter().position(|z| z.id == zoom_id) {
            self.zoom_segments.remove(idx);
            true
        } else {
            false
        }
    }

    pub fn video_at(&self, time_sec: f64) -> Option<(&VideoClip, f64)> {
        for clip in &self.video_clips {
            if let Some(src_t) = clip.source_time_at(time_sec) {
                return Some((clip, src_t));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_and_ripple_delete_works() {
        let mut tl = Timeline::default();
        let asset = Uuid::new_v4();
        let (_id, _) = tl.append_video_clip(asset, "Rush 1".into(), 10.0);
        assert!(tl.split_at(4.0, false));
        assert_eq!(tl.video_clips.len(), 2);
        assert!((tl.video_clips[0].duration_sec - 4.0).abs() < 1e-6);
        assert!((tl.video_clips[1].timeline_start_sec - 4.0).abs() < 1e-6);
        assert!((tl.video_clips[1].source_in_sec - 4.0).abs() < 1e-6);

        let first_id = tl.video_clips[0].id;
        assert!(tl.delete_video_clip(first_id, true));
        assert_eq!(tl.video_clips.len(), 1);
        assert!((tl.video_clips[0].timeline_start_sec - 0.0).abs() < 1e-6);
    }
}
