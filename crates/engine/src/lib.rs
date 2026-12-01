//! Meeting Recorder's engine: everything that is not a user interface.
#![cfg(windows)]

mod encoder;

pub use encoder::{Encoder, Error, SAMPLE_RATE};
