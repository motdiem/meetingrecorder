//! Meeting Recorder's engine: everything that is not a user interface.

pub mod capture;
#[cfg(windows)]
mod encoder;

#[cfg(windows)]
pub use encoder::{Encoder, Error, SAMPLE_RATE};
