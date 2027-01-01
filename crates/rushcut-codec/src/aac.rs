use anyhow::{anyhow, bail, Result};
use fdk_aac::enc::{
    AudioObjectType, BitRate, ChannelMode, Encoder, EncoderParams, Transport,
};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;

/// An AAC-LC stereo track being encoded on its own thread, so that it doesn't hold up the video.
pub(crate) struct AacTrack {
    packets: Receiver<Result<Vec<u8>>>,
    pub packet_count: u64,
    /// Samples per channel in each packet.
    pub packet_len: u32,
    pub sample_rate: u32,
    pub bitrate: u32,
    /// Samples the encoder puts before the real sound. Players must skip them, or the sound
    /// would be late on the picture.
    pub priming: u32,
    /// Length of the real sound, in samples per channel.
    pub len: u64,
}

impl AacTrack {
    /// Encodes interleaved stereo samples with Fraunhofer's encoder.
    pub fn encode(pcm: Vec<f32>, sample_rate: u32, bitrate: u32) -> Result<Self> {
        let encoder = Encoder::new(EncoderParams {
            bit_rate: BitRate::Cbr(bitrate),
            sample_rate,
            transport: Transport::Raw,
            channels: ChannelMode::Stereo,
            audio_object_type: AudioObjectType::Mpeg4LowComplexity,
        })
        .map_err(|e| anyhow!("AAC encoder init error: {e}"))?;
        let info = encoder
            .info()
            .map_err(|e| anyhow!("AAC encoder info error: {e}"))?;

        let len = pcm.len() as u64 / 2;
        // The sound comes out `priming` samples late, so silence has to push its end out.
        let packet_count = (len + info.nDelay as u64).div_ceil(info.frameLength as u64);
        let (sender, packets) = channel();
        thread::spawn(move || {
            let block = info.frameLength as usize * 2;
            let out = vec![0; info.maxOutBufBytes as usize];
            if let Err(e) = encode_packets(&encoder, &pcm, block, out, packet_count, &sender) {
                let _ = sender.send(Err(e));
            }
        });

        Ok(Self {
            packets,
            packet_count,
            packet_len: info.frameLength,
            sample_rate,
            bitrate,
            priming: info.nDelay,
            len,
        })
    }

    /// Waits for the next packet.
    pub fn next_packet(&self) -> Result<Vec<u8>> {
        self.packets
            .recv()
            .map_err(|_| anyhow!("the AAC encoder stopped early"))?
    }
}

fn encode_packets(
    encoder: &Encoder,
    pcm: &[f32],
    block: usize,
    mut out: Vec<u8>,
    packet_count: u64,
    sender: &Sender<Result<Vec<u8>>>,
) -> Result<()> {
    let mut samples = pcm
        .iter()
        .map(|s| (s.clamp(-1.0, 1.0) * 32767.0).round() as i16)
        .chain(std::iter::repeat(0));
    let mut input: Vec<i16> = Vec::with_capacity(block);
    let mut sent = 0;
    while sent < packet_count {
        input.extend(samples.by_ref().take(block - input.len()));
        let r = encoder
            .encode(&input, &mut out)
            .map_err(|e| anyhow!("AAC encode error: {e}"))?;
        if r.input_consumed == 0 && r.output_size == 0 {
            bail!("the AAC encoder stopped early");
        }
        input.drain(..r.input_consumed);
        if r.output_size > 0 {
            if sender.send(Ok(out[..r.output_size].to_vec())).is_err() {
                // The export was cancelled.
                return Ok(());
            }
            sent += 1;
        }
    }
    Ok(())
}
