pub mod audio_mix;
pub mod compositor;
pub mod exporter;

pub use audio_mix::{mix_timeline_to_pcm, write_pcm_to_wav, MASTER_SAMPLE_RATE};
pub use compositor::{compose_frame, video_rect, RgbaFrame};
pub use exporter::{export_project, ExportJob, ExportProgress};
pub use rushcut_codec::{
    decode_audio_to_stereo_48k, decode_frame_rgba_at, probe_media, resize_rgba_nearest, MediaProbeInfo, Mp4VideoStream,
};
