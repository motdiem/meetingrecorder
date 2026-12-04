//! Decodes a recovered file with Symphonia, a decoder unrelated to Windows.

use std::io::Cursor;

use symphonia::core::{
    codecs::audio::AudioDecoderOptions,
    formats::{FormatOptions, TrackType, probe::Hint},
    io::MediaSourceStream,
    meta::MetadataOptions,
};

/// What a file decoded to.
#[derive(Debug, Default)]
pub struct Decoded {
    /// The first channel, between -1 and 1.
    pub samples: Vec<f32>,
    /// Why decoding stopped before the end, if it did.
    pub problem: Option<String>,
}

pub fn decode(file: Vec<u8>) -> Decoded {
    let mut decoded = Decoded::default();
    if let Err(problem) = decode_into(file, &mut decoded.samples) {
        decoded.problem = Some(problem);
    }
    decoded
}

fn decode_into(file: Vec<u8>, samples: &mut Vec<f32>) -> Result<(), String> {
    let source = MediaSourceStream::new(Box::new(Cursor::new(file)), Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(
            &Hint::new(),
            source,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|error| format!("does not open: {error}"))?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or("has no sound")?;
    let id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .ok_or("has no sound")?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|error| format!("cannot be decoded: {error}"))?;
    let mut frame: Vec<f32> = Vec::new();
    let mut packets = 0;
    while let Some(packet) = format
        .next_packet()
        .map_err(|error| format!("cannot be read after {packets} packets: {error}"))?
    {
        if packet.track_id != id {
            continue;
        }
        let audio = decoder
            .decode(&packet)
            .map_err(|error| format!("packet {packets} does not decode: {error}"))?;
        let channels = audio.spec().channels().count();
        audio.copy_to_vec_interleaved(&mut frame);
        samples.extend(frame.iter().step_by(channels.max(1)));
        packets += 1;
    }
    Ok(())
}
