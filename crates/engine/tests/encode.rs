//! Encodes through the engine's public interface with the real Windows encoder,
//! and checks the file with an unrelated decoder.
#![cfg(windows)]

use std::{env, f64::consts::TAU, fs, fs::File, path::Path};

use engine::{Encoder, SAMPLE_RATE};
use symphonia::core::{
    codecs::audio::{AudioDecoderOptions, well_known::CODEC_ID_AAC},
    formats::{FormatOptions, TrackType, probe::Hint},
    io::MediaSourceStream,
    meta::MetadataOptions,
};

struct Decoded {
    samples: Vec<f32>,
    rate: u32,
    channels: usize,
    is_aac_lc: bool,
    coded_bytes: usize,
}

fn decode(path: &Path) -> Decoded {
    let source = MediaSourceStream::new(Box::new(File::open(path).unwrap()), Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(
            &Hint::new(),
            source,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .unwrap();
    let track = format.default_track(TrackType::Audio).unwrap();
    let track_id = track.id;
    let params = track.codec_params.as_ref().unwrap().audio().unwrap();
    // The first five bits of the AudioSpecificConfig are the object type; 2 is AAC-LC.
    let is_aac_lc = params.codec == CODEC_ID_AAC
        && params
            .extra_data
            .as_deref()
            .is_some_and(|config| config[0] >> 3 == 2);
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .unwrap();
    let mut decoded = Decoded {
        samples: Vec::new(),
        rate: 0,
        channels: 0,
        is_aac_lc,
        coded_bytes: 0,
    };
    let mut frame: Vec<f32> = Vec::new();
    while let Some(packet) = format.next_packet().unwrap() {
        if packet.track_id != track_id {
            continue;
        }
        decoded.coded_bytes += packet.data.len();
        let audio = decoder.decode(&packet).unwrap();
        decoded.rate = audio.spec().rate();
        decoded.channels = audio.spec().channels().count();
        audio.copy_to_vec_interleaved(&mut frame);
        decoded.samples.extend_from_slice(&frame);
    }
    decoded
}

fn tone(hertz: f64, seconds: u32) -> Vec<i16> {
    (0..seconds * SAMPLE_RATE)
        .map(|n| {
            let phase = TAU * hertz * f64::from(n) / f64::from(SAMPLE_RATE);
            (phase.sin() * 16_384.0) as i16
        })
        .collect()
}

/// Amplitude of the `hertz` component of `samples`, from 0 to 1.
fn amplitude_at(hertz: f64, samples: &[f32]) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    for (n, &sample) in samples.iter().enumerate() {
        let phase = TAU * hertz * n as f64 / f64::from(SAMPLE_RATE);
        re += f64::from(sample) * phase.cos();
        im += f64::from(sample) * phase.sin();
    }
    2.0 * re.hypot(im) / samples.len() as f64
}

#[test]
fn a_tone_becomes_a_playable_mono_aac_m4a() {
    let path = env::temp_dir().join(format!("engine-tone-{}.m4a", std::process::id()));
    let mut encoder = Encoder::create(&path).unwrap();
    // Uneven chunks: callers are not required to match AAC's frame size.
    for chunk in tone(440.0, 5).chunks(4_321) {
        encoder.write(chunk).unwrap();
    }
    encoder.finish().unwrap();

    let decoded = decode(&path);
    fs::remove_file(&path).unwrap();

    assert!(decoded.is_aac_lc, "codec is not AAC-LC");
    assert_eq!(decoded.channels, 1);
    assert_eq!(decoded.rate, 48_000);

    // The encoder may add a little padding at each end, but must lose nothing.
    let seconds = decoded.samples.len() as f64 / 48_000.0;
    assert!((5.0..5.1).contains(&seconds), "{seconds} s");

    let bits_per_second = decoded.coded_bytes as f64 * 8.0 / seconds;
    assert!(
        (90_000.0..102_000.0).contains(&bits_per_second),
        "{bits_per_second} bit/s"
    );

    // Skip the padding: one second from the middle holds the tone and nothing else.
    let middle = &decoded.samples[96_000..144_000];
    let amplitude = amplitude_at(440.0, middle);
    assert!(
        (0.48..0.52).contains(&amplitude),
        "440 Hz amplitude {amplitude}"
    );
    let elsewhere = amplitude_at(1_000.0, middle);
    assert!(elsewhere < 0.01, "1 kHz amplitude {elsewhere}");
}
