pub mod audio_decoder;
pub mod mp4_decoder;
pub mod mp4_encoder;

pub use audio_decoder::decode_audio_to_stereo_48k;
pub use mp4_decoder::{
    decode_frame_rgba_at, probe_media, resize_rgba_nearest, DecodedRgba, MediaProbeInfo,
    Mp4VideoStream,
};
pub use mp4_encoder::{Mp4EncoderConfig, Mp4VideoWriter};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pure_rust_mp4_h264_aac_roundtrip() {
        let tmp = std::env::temp_dir().join("rushcut_codec_roundtrip_test.mp4");
        let _ = std::fs::remove_file(&tmp);

        let w = 160u32;
        let h = 120u32;
        let fps = 30u32;
        let mut writer = Mp4VideoWriter::create(
            &tmp,
            Mp4EncoderConfig {
                width: w,
                height: h,
                fps,
                video_bitrate_bps: 1_500_000,
                audio_sample_rate: Some(48_000),
                audio_bitrate_bps: 128_000,
                title: Some("Roundtrip Test".into()),
                realtime: false,
            },
        )
        .expect("create writer");

        // Write 6 RGBA gradient frames
        for f in 0..6u8 {
            let mut rgba = vec![0u8; (w * h * 4) as usize];
            for px in rgba.chunks_exact_mut(4) {
                px[0] = 40 + f * 30;
                px[1] = 120;
                px[2] = 220;
                px[3] = 255;
            }
            writer.write_rgba_frame(&rgba).expect("write video frame");
        }

        // Write 0.2s of stereo 440Hz sine wave
        let frames = 9_600usize;
        let mut pcm = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let s = ((i as f32 * 440.0 * std::f32::consts::TAU) / 48_000.0).sin() * 0.25;
            pcm.push(s);
            pcm.push(s);
        }
        writer
            .write_stereo_f32_audio(&pcm)
            .expect("write AAC audio");
        writer.finish().expect("finalize MP4");

        let info = probe_media(&tmp).expect("probe generated MP4");
        assert!(info.has_video);
        assert!(info.has_audio);
        assert_eq!(info.width, w);
        assert_eq!(info.height, h);

        let decoded = decode_frame_rgba_at(&tmp, 0.05, w, h).expect("decode MP4 frame");
        assert_eq!(decoded.len(), (w * h * 4) as usize);

        let _ = std::fs::remove_file(&tmp);
    }
}
