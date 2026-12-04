//! Encodes through the engine's public interface with the real Windows encoder,
//! and checks the file with an unrelated decoder.
#![cfg(windows)]

use std::{
    env,
    f64::consts::TAU,
    fs,
    fs::File,
    ops::Range,
    path::{Path, PathBuf},
};

use engine::{Container, Encoder, FrameEncoder};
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
    /// The length that the file declares, which players show, if it does.
    declared_seconds: Option<f64>,
}

fn decode(path: &Path) -> Decoded {
    let source = MediaSourceStream::new(Box::new(File::open(path).unwrap()), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(extension);
    }
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            source,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .unwrap();
    let info = format.media_info();
    let declared_seconds = info.duration.zip(info.time_base).map(|(duration, time)| {
        duration.get() as f64 * f64::from(time.numer.get()) / f64::from(time.denom.get())
    });
    let track = format.default_track(TrackType::Audio).unwrap();
    let track_id = track.id;
    let params = track.codec_params.as_ref().unwrap().audio().unwrap();
    // The first five bits of the AudioSpecificConfig are the object type; 2 is AAC-LC. An ADTS
    // stream has none, but each frame's header has the object type less one, in the two bits
    // after the first 16.
    let is_aac_lc = params.codec == CODEC_ID_AAC
        && match params.extra_data.as_deref() {
            Some(config) => config[0] >> 3 == 2,
            None => fs::read(path).unwrap()[2] >> 6 == 1,
        };
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .unwrap();
    let mut decoded = Decoded {
        samples: Vec::new(),
        rate: 0,
        channels: 0,
        is_aac_lc,
        coded_bytes: 0,
        declared_seconds,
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

/// Five seconds of a rising tone, so that missing or moved parts show. It fades in and
/// out over 50 ms, because AAC encoders reproduce a quicker edge less exactly.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a sine within the i16 range"
)]
fn rising_tone() -> Vec<i16> {
    (0..240_000_u32)
        .map(|n| {
            let seconds = f64::from(n) / 48_000.0;
            let hertz_so_far = 300.0 * seconds + 100.0 * seconds * seconds;
            let fade = f64::from(n.min(239_999 - n)) / 2_400.0;
            ((TAU * hertz_so_far).sin() * fade.min(1.0) * 16_384.0) as i16
        })
        .collect()
}

fn encode(path: &Path, chunks: &mut dyn Iterator<Item = &[i16]>) {
    encode_as(path, Container::Mp4, chunks);
}

fn encode_as(path: &Path, container: Container, chunks: &mut dyn Iterator<Item = &[i16]>) {
    let mut encoder = Encoder::create_as(path, container).unwrap();
    for chunk in chunks {
        encoder.write(chunk).unwrap();
    }
    encoder.finish().unwrap();
}

/// Checks that the file at `path` holds `tone` from its first sample to its last, and declares
/// its length, then removes the file.
fn assert_holds(path: &Path, tone: &[i16]) {
    assert_holds_maybe_declared(path, tone, true);
}

/// Checks that the file at `path` holds `tone` from its first sample to its last, then removes
/// the file. Unless `declares_length`, it does not check any length that the file declares.
fn assert_holds_maybe_declared(path: &Path, tone: &[i16], declares_length: bool) {
    let decoded = decode(path);
    fs::remove_file(path).unwrap();

    assert!(decoded.is_aac_lc, "codec is not AAC-LC");
    assert_eq!(decoded.channels, 1);
    assert_eq!(decoded.rate, 48_000);

    // The encoder may pad each end a little.
    let seconds = decoded.samples.len() as f64 / 48_000.0;
    assert!((5.0..5.1).contains(&seconds), "decoded {seconds} s");
    if declares_length {
        let declared = decoded.declared_seconds.expect("a declared length");
        assert!((4.95..5.1).contains(&declared), "declares {declared} s");
    }

    let bits_per_second = decoded.coded_bytes as f64 * 8.0 / seconds;
    assert!(
        (90_000.0..102_000.0).contains(&bits_per_second),
        "{bits_per_second} bit/s"
    );

    // The encoder delays the tone by a fixed amount, found by trying each in the middle.
    let wanted: Vec<f32> = tone.iter().map(|&s| f32::from(s) / 32_768.0).collect();
    let error_at = |delay: usize, range: Range<usize>| {
        let pairs = range
            .clone()
            .map(|n| wanted[n] - decoded.samples[n + delay]);
        (pairs.map(|e| e * e).sum::<f32>() / range.len() as f32).sqrt()
    };
    let spare = decoded.samples.len() - wanted.len();
    let delay = (0..=spare)
        .min_by(|&a, &b| error_at(a, 100_000..104_800).total_cmp(&error_at(b, 100_000..104_800)))
        .unwrap();

    // Every 10 ms must match. The tone itself has an RMS of 0.35, but the fades are quiet
    // enough that about 10 ms missing from either end would pass.
    for start in (0..wanted.len()).step_by(480) {
        let error = error_at(delay, start..start + 480);
        assert!(
            error < 0.05,
            "error {error} at sample {start}, delay {delay}"
        );
    }

    // What surrounds the tone is the encoder's padding, which must be near silence.
    let end = delay + wanted.len();
    for (n, sample) in decoded.samples.iter().enumerate() {
        let is_padding = n < delay || n >= end;
        assert!(
            !is_padding || sample.abs() < 0.05,
            "padding sample {n} is {sample}"
        );
    }
}

fn temp_path(name: &str) -> PathBuf {
    env::temp_dir().join(format!("engine-{}-{name}", std::process::id()))
}

#[test]
fn a_tone_becomes_a_playable_mono_aac_m4a() {
    let path = temp_path("tone.m4a");
    let tone = rising_tone();
    // Uneven chunks: callers are not required to match AAC's frame size.
    encode(&path, &mut tone.chunks(4_321));
    assert_holds(&path, &tone);
}

#[test]
fn one_long_write_is_kept_whole() {
    let path = temp_path("long.m4a");
    let tone = rising_tone();
    encode(&path, &mut [tone.as_slice()].into_iter());
    assert_holds(&path, &tone);
}

#[test]
fn the_container_does_not_depend_on_the_file_name() {
    let path = temp_path("tone.unfinished");
    let tone = rising_tone();
    encode(&path, &mut tone.chunks(48_000));
    assert_holds(&path, &tone);
}

#[test]
fn a_fragmented_mp4_holds_the_tone() {
    let path = temp_path("fragmented.m4a");
    let tone = rising_tone();
    encode_as(&path, Container::FragmentedMp4, &mut tone.chunks(4_321));
    assert_holds_maybe_declared(&path, &tone, false);
}

#[test]
fn an_adts_stream_holds_the_tone() {
    let path = temp_path("tone.aac");
    let tone = rising_tone();
    encode_as(&path, Container::Adts, &mut tone.chunks(4_321));
    assert_holds_maybe_declared(&path, &tone, false);
}

/// An ADTS header for an AAC-LC frame at 48 kHz in mono, as ISO/IEC 13818-7 lays it out.
fn adts_header(frame: usize) -> [u8; 7] {
    let length = frame as u64 + 7;
    let bits = 0xFFF1_u64 << 40 // sync, MPEG-4, no checksum
        | 1 << 38 // AAC-LC
        | 3 << 34 // 48 kHz
        | 1 << 30 // mono
        | length << 13
        | 0x7FF << 2; // variable bit rate
    bits.to_be_bytes()[1..].try_into().unwrap()
}

#[test]
fn frames_with_no_container_hold_the_tone() {
    let tone = rising_tone();
    let mut encoder = FrameEncoder::create().unwrap();
    // AAC-LC at 48 kHz in mono.
    assert_eq!(encoder.config(), [0x11, 0x88]);
    let mut frames = Vec::new();
    for chunk in tone.chunks(4_321) {
        frames.extend(encoder.encode(chunk).unwrap());
    }
    frames.extend(encoder.finish().unwrap());
    let stream: Vec<u8> = frames
        .iter()
        .flat_map(|frame| [&adts_header(frame.len())[..], frame].concat())
        .collect();
    let path = temp_path("frames.aac");
    fs::write(&path, stream).unwrap();
    assert_holds_maybe_declared(&path, &tone, false);
}

#[test]
fn windows_decodes_what_was_encoded() {
    let path = temp_path("decoded.m4a");
    encode(&path, &mut rising_tone().chunks(48_000));
    let samples = engine::decoded_samples(&path).unwrap();
    fs::remove_file(&path).unwrap();
    // The encoder may pad each end a little.
    assert!((240_000..245_000).contains(&samples), "{samples} samples");
}

#[test]
fn windows_does_not_decode_what_is_not_sound() {
    let path = temp_path("not-sound.m4a");
    fs::write(&path, b"This is not sound.").unwrap();
    let decoded = engine::decoded_samples(&path);
    fs::remove_file(&path).unwrap();
    assert!(decoded.is_err());
}
