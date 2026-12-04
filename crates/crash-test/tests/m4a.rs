//! Writes AAC frames into an `.m4a`, and reads the packets back with Symphonia's MP4 reader.
#![expect(clippy::cast_possible_truncation, reason = "the test frames are small")]

use std::io::Cursor;

use crash_test::{Aac, m4a};
use symphonia::core::{
    codecs::audio::well_known::CODEC_ID_AAC,
    formats::{FormatOptions, TrackType, probe::Hint},
    io::MediaSourceStream,
    meta::MetadataOptions,
};

struct Read {
    config: Vec<u8>,
    rate: u32,
    channels: usize,
    /// In samples, as the file declares it.
    duration: u64,
    /// Each with its start, in samples.
    packets: Vec<(i64, Vec<u8>)>,
}

fn read(file: Vec<u8>) -> Read {
    let source = MediaSourceStream::new(Box::new(Cursor::new(file)), Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(
            &Hint::new(),
            source,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .unwrap();
    let duration = format.media_info().duration.unwrap().get();
    let track = format.default_track(TrackType::Audio).unwrap();
    let time = track.time_base.unwrap();
    let id = track.id;
    let params = track.codec_params.as_ref().unwrap().audio().unwrap();
    assert_eq!(params.codec, CODEC_ID_AAC);
    // Times are in samples.
    assert_eq!(
        (time.numer.get(), time.denom.get()),
        (1, params.sample_rate.unwrap())
    );
    let mut read = Read {
        config: params.extra_data.as_deref().unwrap().to_vec(),
        rate: params.sample_rate.unwrap(),
        channels: params.channels.as_ref().unwrap().count(),
        duration,
        packets: Vec::new(),
    };
    while let Some(packet) = format.next_packet().unwrap() {
        assert_eq!(packet.track_id, id);
        assert_eq!(packet.dur.get(), 1_024);
        read.packets.push((packet.pts.get(), packet.data.to_vec()));
    }
    read
}

/// Frames of different lengths and contents, so that a mix-up shows.
fn frames(count: usize) -> Vec<Vec<u8>> {
    (0..count)
        .map(|n| (0..=n % 700).map(|b| (b * 7 + n) as u8).collect())
        .collect()
}

#[test]
fn every_frame_is_one_packet_of_1024_samples_in_order() {
    for count in [1, 2, 1_000] {
        let aac = Aac {
            config: vec![0x11, 0x88],
            frames: frames(count),
        };
        let read = read(m4a::write(&aac).unwrap());
        assert_eq!(read.config, [0x11, 0x88]);
        assert_eq!((read.rate, read.channels), (48_000, 1));
        assert_eq!(read.duration, count as u64 * 1_024);
        let expected: Vec<_> = (0..count as i64)
            .map(|n| n * 1_024)
            .zip(frames(count))
            .collect();
        assert_eq!(read.packets, expected, "{count} frames");
    }
}

#[test]
fn the_rate_and_channels_come_from_the_config() {
    // AAC-LC, 44.1 kHz, stereo.
    let aac = Aac {
        config: vec![0x12, 0x10],
        frames: frames(3),
    };
    let read = read(m4a::write(&aac).unwrap());
    assert_eq!((read.rate, read.channels), (44_100, 2));
}
