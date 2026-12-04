//! Meeting Recorder's engine: everything that is not a user interface.

pub mod capture;
#[cfg(windows)]
mod decoder;
#[cfg(windows)]
mod encoder;

#[cfg(windows)]
pub use decoder::decoded_samples;
#[cfg(windows)]
pub use encoder::{Container, Encoder, Error, FrameEncoder, SAMPLE_RATE};
