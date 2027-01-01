use crate::aac::AacTrack;
use anyhow::{anyhow, bail, Context, Result};
use mp4::{
    AacConfig, AudioObjectType, AvcConfig, BoxHeader, BoxType, ChannelConfig, FtypBox, MediaConfig,
    MoovBox, Mp4Box, Mp4Config, Mp4Sample, Mp4Writer, ReadBox, SampleFreqIndex, TrackConfig,
    TrackType, WriteBox,
};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::time::{SystemTime, UNIX_EPOCH};

/// Ticks per second of the file and of its video track. Common frame rates are whole numbers of
/// ticks.
const TIMESCALE: u32 = 90_000;
const VIDEO: u32 = 1;
const AUDIO: u32 = 2;
/// Seconds from 1904, where MP4 dates start, to 1970.
const MP4_EPOCH: u64 = 2_082_844_800;

/// Writes H.264 and AAC to an MP4 file as they come, so that a long recording doesn't fill the
/// memory.
///
/// The index (`moov`) is only known at the end. When the length is known from the start, room is
/// kept for it at the front so that the video can start playing before it is fully downloaded.
pub(crate) struct Mp4Muxer {
    mp4: Mp4Writer<BufWriter<File>>,
    /// Start of the room kept for the index, if any.
    index_room: Option<u64>,
    media_start: u64,
    /// Last frame received: its duration is only known once the next one comes.
    pending: Option<Frame>,
    frame_duration: u32,
    audio: Option<AacTrack>,
    audio_written: u64,
}

struct Frame {
    start: u64,
    data: Vec<u8>,
    is_keyframe: bool,
}

pub(crate) struct VideoTrack {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub sps: Vec<u8>,
    pub pps: Vec<u8>,
}

impl Mp4Muxer {
    /// `file` must be readable too, as the index is completed at the end.
    /// `expected_frames` makes room for the index at the front of the file.
    pub fn create(
        file: File,
        video: VideoTrack,
        audio: Option<AacTrack>,
        expected_frames: Option<u64>,
    ) -> Result<Self> {
        let mut out = BufWriter::new(file);

        let brand = |s: &str| s.parse().expect("four letters");
        let config = Mp4Config {
            major_brand: brand("isom"),
            minor_version: 512,
            compatible_brands: ["isom", "iso2", "avc1", "mp41"].map(brand).to_vec(),
            timescale: TIMESCALE,
        };
        let ftyp = FtypBox {
            major_brand: config.major_brand,
            minor_version: config.minor_version,
            compatible_brands: config.compatible_brands.clone(),
        };

        let mut index_room = None;
        if let Some(frames) = expected_frames {
            let packets = audio.as_ref().map_or(0, |a| a.packet_count);
            // About 4 bytes each, doubled to cover the rest of the index.
            let room = 16 * 1024 + 8 * (frames + packets);
            ftyp.write_box(&mut out)?;
            let start = out.stream_position()?;
            // The writer adds its own `ftyp`: count it in the free space.
            BoxHeader::new(BoxType::FreeBox, room + ftyp.box_size()).write(&mut out)?;
            out.seek(SeekFrom::Start(start + room))?;
            index_room = Some(start);
        }
        let media_start = out.stream_position()? + ftyp.box_size();
        let mut mp4 = Mp4Writer::write_start(out, &config)?;

        mp4.add_track(&TrackConfig {
            track_type: TrackType::Video,
            timescale: TIMESCALE,
            language: "und".into(),
            media_conf: MediaConfig::AvcConfig(AvcConfig {
                width: video.width.try_into()?,
                height: video.height.try_into()?,
                seq_param_set: video.sps,
                pic_param_set: video.pps,
            }),
        })?;
        if let Some(audio) = &audio {
            mp4.add_track(&TrackConfig {
                track_type: TrackType::Audio,
                timescale: audio.sample_rate,
                language: "und".into(),
                media_conf: MediaConfig::AacConfig(AacConfig {
                    bitrate: audio.bitrate,
                    profile: AudioObjectType::AacLowComplexity,
                    freq_index: match audio.sample_rate {
                        48_000 => SampleFreqIndex::Freq48000,
                        44_100 => SampleFreqIndex::Freq44100,
                        other => bail!("unsupported audio rate: {other} Hz"),
                    },
                    chan_conf: ChannelConfig::Stereo,
                }),
            })?;
        }

        Ok(Self {
            mp4,
            index_room,
            media_start,
            pending: None,
            frame_duration: TIMESCALE / video.fps,
            audio,
            audio_written: 0,
        })
    }

    /// Adds a frame shown from `pts` seconds. `data` is made of NAL units with 4-byte lengths.
    pub fn write_video(&mut self, pts: f64, data: Vec<u8>, is_keyframe: bool) -> Result<()> {
        // The first frame is shown from the very beginning, even if it was captured a bit late.
        let start = match &self.pending {
            None => 0,
            Some(last) => ((pts * TIMESCALE as f64).round() as u64).max(last.start + 1),
        };
        let frame = Frame { start, data, is_keyframe };
        if let Some(last) = self.pending.replace(frame) {
            let duration = (start - last.start) as u32;
            self.write_frame(last, duration)?;
        }
        Ok(())
    }

    fn write_frame(&mut self, frame: Frame, duration: u32) -> Result<()> {
        // Sound and picture of the same moment stay close together in the file.
        self.write_audio_until(frame.start)?;
        let sample = Mp4Sample {
            start_time: frame.start,
            duration,
            rendering_offset: 0,
            is_sync: frame.is_keyframe,
            bytes: frame.data.into(),
        };
        self.mp4.write_sample(VIDEO, &sample)?;
        Ok(())
    }

    fn write_audio_until(&mut self, end: u64) -> Result<()> {
        let Some(audio) = &self.audio else {
            return Ok(());
        };
        while self.audio_written < audio.packet_count {
            let start = self.audio_written * audio.packet_len as u64;
            if start.saturating_mul(TIMESCALE as u64) / audio.sample_rate as u64 > end {
                break;
            }
            let sample = Mp4Sample {
                start_time: start,
                duration: audio.packet_len,
                rendering_offset: 0,
                is_sync: true,
                bytes: audio.next_packet()?.into(),
            };
            self.mp4.write_sample(AUDIO, &sample)?;
            self.audio_written += 1;
        }
        Ok(())
    }

    pub fn finish(mut self, title: Option<&str>) -> Result<()> {
        if let Some(last) = self.pending.take() {
            self.write_frame(last, self.frame_duration)?;
        }
        self.write_audio_until(u64::MAX)?;
        self.mp4.write_end()?;
        let mut file = self
            .mp4
            .into_writer()
            .into_inner()
            .map_err(|e| anyhow!("could not write the end of the video: {e}"))?;

        let index_start = self.media_start + media_size(&mut file, self.media_start)?;
        let mut index = read_index(&mut file, index_start)?;
        complete_index(&mut index, self.audio.as_ref());
        let mut bytes = Vec::with_capacity(index.box_size() as usize + 1024);
        index.write_box(&mut bytes)?;
        fix_sound_description(&mut bytes);
        if let Some(title) = title {
            bytes.extend(title_box(title));
            let size = bytes.len() as u32;
            bytes[..4].copy_from_slice(&size.to_be_bytes());
        }

        // Any room left over must fit the header of a `free` box.
        let size = bytes.len() as u64;
        match self.index_room {
            Some(start) if start + size + 8 <= self.media_start => {
                BoxHeader::new(BoxType::FreeBox, self.media_start - start - size)
                    .write(&mut bytes)?;
                file.seek(SeekFrom::Start(start))?;
                file.write_all(&bytes)?;
                file.set_len(index_start)?;
            }
            _ => {
                file.seek(SeekFrom::Start(index_start))?;
                file.write_all(&bytes)?;
                file.set_len(index_start + size)?;
            }
        }
        Ok(())
    }
}

/// Size of the `mdat` box at `start`, on 64 bits above 4 GB.
fn media_size(file: &mut File, start: u64) -> Result<u64> {
    let mut header = [0u8; 16];
    file.seek(SeekFrom::Start(start))?;
    file.read_exact(&mut header)?;
    let (short, long) = (&header[..4], &header[8..]);
    Ok(match u32::from_be_bytes(short.try_into()?) {
        1 => u64::from_be_bytes(long.try_into()?),
        size => size as u64,
    })
}

fn read_index(file: &mut File, start: u64) -> Result<MoovBox> {
    let mut reader = BufReader::new(file);
    reader.seek(SeekFrom::Start(start))?;
    let header = BoxHeader::read(&mut reader)?;
    if header.name != BoxType::MoovBox {
        bail!("the video index is not where it should be");
    }
    MoovBox::read_box(&mut reader, header.size).context("could not read the video index back")
}

/// Adds what the `mp4` crate leaves out: exact durations, the date, and the silence to skip
/// before the sound.
fn complete_index(index: &mut MoovBox, audio: Option<&AacTrack>) {
    let mut total = 0;
    for track in &mut index.traks {
        let media = &track.mdia.mdhd;
        let mut duration = media.duration * TIMESCALE as u64 / media.timescale as u64;
        if let Some(audio) = audio.filter(|_| track.tkhd.track_id == AUDIO) {
            duration = audio.len * TIMESCALE as u64 / audio.sample_rate as u64;
            let list = track
                .edts
                .get_or_insert_with(Default::default)
                .elst
                .get_or_insert_with(Default::default);
            list.version = 1;
            list.entries.resize_with(1, Default::default);
            list.entries[0].segment_duration = duration;
            list.entries[0].media_time = audio.priming as u64;
            list.entries[0].media_rate = 1;
        }
        track.tkhd.duration = duration;
        track.tkhd.version = (duration > u32::MAX as u64) as u8;
        total = total.max(duration);
    }
    index.mvhd.duration = total;
    index.mvhd.version = (total > u32::MAX as u64) as u8;
    if let Ok(now) = SystemTime::now().duration_since(UNIX_EPOCH) {
        index.mvhd.creation_time = now.as_secs() + MP4_EPOCH;
        index.mvhd.modification_time = index.mvhd.creation_time;
    }
}

/// The `mp4` crate writes zeros for the length and the value that end the AAC description
/// (`esds`), where the standard wants 1 and 2. Strict players then refuse the sound.
fn fix_sound_description(index: &mut [u8]) {
    const WRONG_END: [u8; 3] = [6, 0, 0];
    let found = (4..index.len().saturating_sub(4)).find_map(|name| {
        if &index[name..name + 4] != b"esds" {
            return None;
        }
        let size = u32::from_be_bytes(index[name - 4..name].try_into().ok()?);
        let end = name - 4 + size as usize;
        index.get(name..end)?.ends_with(&WRONG_END).then_some(end)
    });
    if let Some(end) = found {
        index[end - 2..end].copy_from_slice(&[1, 2]);
    }
}

/// Title, stored the way iTunes does, which is what players read.
fn title_box(title: &str) -> Vec<u8> {
    const TEXT: [u8; 8] = [0, 0, 0, 1, 0, 0, 0, 0];
    let data = raw_box(b"data", &[&TEXT, title.as_bytes()]);
    let list = raw_box(b"ilst", &[&raw_box(b"\xa9nam", &[&data])]);
    let handler = raw_box(b"hdlr", &[&[0; 8], b"mdirappl", &[0; 9]]);
    raw_box(b"udta", &[&raw_box(b"meta", &[&[0; 4], &handler, &list])])
}

fn raw_box(name: &[u8; 4], content: &[&[u8]]) -> Vec<u8> {
    let content = content.concat();
    let size = (content.len() + 8) as u32;
    [&size.to_be_bytes(), &name[..], &content].concat()
}
