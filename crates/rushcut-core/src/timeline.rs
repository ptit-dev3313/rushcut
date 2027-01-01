use crate::zoom::ZoomSegment;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

/// Shortest clip a trim can leave.
const MIN_CLIP_SEC: f64 = 0.15;

/// Where a clip was when a gesture began; see [`crate::Project::clip_spans`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipSpan {
    pub id: Uuid,
    pub start: f64,
    pub source_in: f64,
    pub duration: f64,
    pub speed: f64,
    /// Longest it can be before running past its source.
    pub longest: f64,
}

impl ClipSpan {
    pub fn end(&self) -> f64 {
        self.start + self.duration
    }
}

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
    /// Clips with the same value move, trim and get deleted together.
    #[serde(default)]
    pub group: Option<Uuid>,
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
    #[serde(default)]
    pub group: Option<Uuid>,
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
            group: None,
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
            group: None,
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
                group: orig.group,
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
                        group: clip.group,
                    };
                    clip.duration_sec = left_dur;
                    clip.fade_out_sec = 0.01;
                    new_audio.push(right);
                    did_split = true;
                }
            }
            self.audio_clips.extend(new_audio);
        }

        if did_split {
            self.separate_groups_at(time_sec);
        }
        did_split
    }

    /// Gives the part of each group after a cut its own group, so both halves move freely.
    fn separate_groups_at(&mut self, time_sec: f64) {
        let mut renamed = HashMap::new();
        let groups = self
            .video_clips
            .iter_mut()
            .map(|c| (c.timeline_start_sec, &mut c.group))
            .chain(
                self.audio_clips
                    .iter_mut()
                    .map(|c| (c.timeline_start_sec, &mut c.group)),
            );
        for (start, group) in groups {
            if let Some(id) = group.filter(|_| start >= time_sec - 1e-6) {
                *group = Some(*renamed.entry(id).or_insert_with(Uuid::new_v4));
            }
        }
    }

    /// Id and group of every clip, video first.
    fn clip_groups(&self) -> impl Iterator<Item = (Uuid, Option<Uuid>)> + '_ {
        let video = self.video_clips.iter().map(|c| (c.id, c.group));
        video.chain(self.audio_clips.iter().map(|c| (c.id, c.group)))
    }

    /// The given clips plus everything grouped with them. Unknown ids are left out.
    pub fn with_groups(&self, ids: &[Uuid]) -> Vec<Uuid> {
        let groups: Vec<Uuid> = self
            .clip_groups()
            .filter(|(id, _)| ids.contains(id))
            .filter_map(|(_, group)| group)
            .collect();
        self.clip_groups()
            .filter(|(id, group)| ids.contains(id) || group.is_some_and(|g| groups.contains(&g)))
            .map(|(id, _)| id)
            .collect()
    }

    /// Whether these clips are one whole group of at least two.
    pub fn is_one_group(&self, ids: &[Uuid]) -> bool {
        let mut groups = self
            .clip_groups()
            .filter(|(id, _)| ids.contains(id))
            .map(|(_, group)| group);
        let Some(Some(first)) = groups.next() else {
            return false;
        };
        let mut others = groups.peekable();
        others.peek().is_some() && others.all(|g| g == Some(first))
    }

    pub fn group(&mut self, ids: &[Uuid]) {
        self.set_group(ids, Some(Uuid::new_v4()));
    }

    pub fn ungroup(&mut self, ids: &[Uuid]) {
        self.set_group(ids, None);
    }

    fn set_group(&mut self, ids: &[Uuid], group: Option<Uuid>) {
        for c in self.video_clips.iter_mut().filter(|c| ids.contains(&c.id)) {
            c.group = group;
        }
        for c in self.audio_clips.iter_mut().filter(|c| ids.contains(&c.id)) {
            c.group = group;
        }
    }

    fn place(&mut self, span: ClipSpan) {
        if let Some(c) = self.video_clips.iter_mut().find(|c| c.id == span.id) {
            c.timeline_start_sec = span.start;
            c.source_in_sec = span.source_in;
            c.duration_sec = span.duration;
        } else if let Some(c) = self.audio_clips.iter_mut().find(|c| c.id == span.id) {
            c.timeline_start_sec = span.start;
            c.source_in_sec = span.source_in;
            c.duration_sec = span.duration;
        }
    }

    /// Puts the clips `dt` seconds away from `spans`, all by the same amount.
    pub fn move_clips(&mut self, spans: &[ClipSpan], dt: f64) {
        let dt = spans.iter().fold(dt, |dt, s| dt.max(-s.start));
        for s in spans {
            self.place(ClipSpan { start: s.start + dt, ..*s });
        }
    }

    /// Moves the start of the clips by `dt` seconds from `spans`; their end stays.
    pub fn trim_starts(&mut self, spans: &[ClipSpan], dt: f64) {
        let dt = spans.iter().fold(dt, |dt, s| dt.min(s.duration - MIN_CLIP_SEC));
        let dt = spans
            .iter()
            .fold(dt, |dt, s| dt.max(-s.start).max(-s.source_in / s.speed));
        for s in spans {
            self.place(ClipSpan {
                start: s.start + dt,
                source_in: (s.source_in + dt * s.speed).max(0.0),
                duration: s.duration - dt,
                ..*s
            });
        }
    }

    /// Moves the end of the clips by `dt` seconds from `spans`; their start stays.
    pub fn trim_ends(&mut self, spans: &[ClipSpan], dt: f64) {
        let dt = spans.iter().fold(dt, |dt, s| dt.min(s.longest - s.duration));
        let dt = spans.iter().fold(dt, |dt, s| dt.max(MIN_CLIP_SEC - s.duration));
        for s in spans {
            self.place(ClipSpan { duration: s.duration + dt, ..*s });
        }
    }

    /// Deletes the clips and closes the gaps left by the videos among them.
    pub fn delete_clips(&mut self, ids: &[Uuid]) {
        let mut gaps: Vec<(f64, f64)> = self
            .video_clips
            .iter()
            .filter(|c| ids.contains(&c.id))
            .map(|c| (c.timeline_start_sec, c.duration_sec))
            .collect();
        self.video_clips.retain(|c| !ids.contains(&c.id));
        self.audio_clips.retain(|c| !ids.contains(&c.id));
        gaps.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (start, duration) in gaps {
            self.close_gap(start, duration);
        }
    }

    /// Shifts later videos, the sound grouped with them, and zooms to the left.
    fn close_gap(&mut self, pivot: f64, gap: f64) {
        let mut groups = Vec::new();
        for clip in &mut self.video_clips {
            if clip.timeline_start_sec >= pivot {
                clip.timeline_start_sec = (clip.timeline_start_sec - gap).max(0.0);
                groups.extend(clip.group);
            }
        }
        for clip in &mut self.audio_clips {
            let follows = clip.group.is_some_and(|g| groups.contains(&g));
            if follows && clip.timeline_start_sec >= pivot {
                let start = clip.timeline_start_sec - gap;
                // Sound that would begin before 0 loses that part, to stay in sync.
                let cut = (-start).max(0.0);
                clip.timeline_start_sec = start + cut;
                clip.source_in_sec += cut;
                clip.duration_sec = (clip.duration_sec - cut).max(MIN_CLIP_SEC);
            }
        }
        for z in &mut self.zoom_segments {
            if z.start_sec >= pivot {
                z.start_sec = (z.start_sec - gap).max(0.0);
                z.end_sec = (z.end_sec - gap).max(z.start_sec + 0.2);
            }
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
    use crate::project::{AssetKind, MediaAsset, Project};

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
        tl.delete_clips(&[first_id]);
        assert_eq!(tl.video_clips.len(), 1);
        assert!((tl.video_clips[0].timeline_start_sec - 0.0).abs() < 1e-6);
    }

    fn grouped_recording() -> Project {
        let mut p = Project::new("t");
        for (i, name) in ["A", "B"].into_iter().enumerate() {
            let v = p.add_asset(asset(name, AssetKind::VideoRush));
            let m = p.add_asset(asset(&format!("{name} (Mic)"), AssetKind::MicrophoneAudio));
            let t = &mut p.timeline;
            let (video, start) = t.append_video_clip(v, name.into(), 10.0);
            let mic = t.add_audio_clip(m, "m".into(), AudioTrackKind::Microphone, start, 10.0);
            t.group(&[video, mic]);
            assert_eq!(start, i as f64 * 10.0);
        }
        p
    }

    fn asset(name: &str, kind: AssetKind) -> MediaAsset {
        MediaAsset {
            id: Uuid::new_v4(),
            name: name.into(),
            kind,
            path: "x".into(),
            duration_sec: 10.0,
            width: 2,
            height: 2,
            fps: 30.0,
            cursor_track_path: None,
        }
    }

    /// Start, source start and duration of every video, then every sound.
    fn layout(t: &Timeline) -> Vec<(f64, f64, f64)> {
        let v = t.video_clips.iter();
        let v = v.map(|c| (c.timeline_start_sec, c.source_in_sec, c.duration_sec));
        let a = t.audio_clips.iter();
        v.chain(a.map(|c| (c.timeline_start_sec, c.source_in_sec, c.duration_sec)))
            .collect()
    }

    #[test]
    fn a_group_moves_and_trims_together() {
        let mut p = grouped_recording();
        let second = p.timeline.video_clips[1].id;
        let members = p.timeline.with_groups(&[second]);
        assert_eq!(members, [second, p.timeline.audio_clips[1].id]);
        assert!(p.timeline.is_one_group(&members));

        let spans = p.clip_spans(&members);
        p.timeline.move_clips(&spans, 3.0);
        assert_eq!(layout(&p.timeline)[1], (13.0, 0.0, 10.0));
        assert_eq!(layout(&p.timeline)[3], (13.0, 0.0, 10.0));
        p.timeline.move_clips(&spans, -99.0);
        assert_eq!(layout(&p.timeline)[1].0, 0.0);
        p.timeline.move_clips(&spans, 0.0);

        p.timeline.trim_starts(&spans, 2.0);
        assert_eq!(layout(&p.timeline)[1], (12.0, 2.0, 8.0));
        assert_eq!(layout(&p.timeline)[3], (12.0, 2.0, 8.0));
        p.timeline.trim_ends(&spans, 5.0);
        assert_eq!(layout(&p.timeline)[3], (10.0, 0.0, 10.0), "no longer than the file");

        p.timeline.ungroup(&members);
        assert_eq!(p.timeline.with_groups(&[second]), [second]);
        assert!(!p.timeline.is_one_group(&members));
    }

    #[test]
    fn split_halves_are_separate_groups_and_gaps_close_with_the_sound() {
        let mut p = grouped_recording();
        let t = &mut p.timeline;
        assert!(t.split_at(4.0, true));
        let left = t.with_groups(&[t.video_clips[0].id]);
        let right = t.with_groups(&[t.video_clips[1].id]);
        assert_eq!((left.len(), right.len()), (2, 2));
        assert!(left.iter().all(|id| !right.contains(id)));

        t.delete_clips(&left);
        let sorted = |mut v: Vec<(f64, f64, f64)>| {
            v.sort_by(|a, b| a.0.total_cmp(&b.0));
            v
        };
        let layout = layout(t);
        let expected = [(0.0, 4.0, 6.0), (6.0, 0.0, 10.0)];
        assert_eq!(sorted(layout[..2].to_vec()), expected);
        assert_eq!(sorted(layout[2..].to_vec()), expected);
    }

    #[test]
    fn recordings_of_older_projects_get_grouped_once() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("p.rushcut");
        let mut p = grouped_recording();
        p.timeline.split_at(4.0, true);
        let all: Vec<Uuid> = p.timeline.clip_groups().map(|c| c.0).collect();
        p.timeline.ungroup(&all);
        // A project saved by this version stays as the user left it.
        p.save(&path).unwrap();
        assert!(Project::load(&path).unwrap().timeline.clip_groups().all(|c| c.1.is_none()));

        let mut json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        json.as_object_mut().unwrap().remove("format");
        std::fs::write(&path, json.to_string()).unwrap();
        let t = Project::load(&path).unwrap().timeline;
        assert_eq!(t.video_clips.len(), 3);
        for v in &t.video_clips {
            assert_eq!(t.with_groups(&[v.id]).len(), 2);
        }
    }
}
