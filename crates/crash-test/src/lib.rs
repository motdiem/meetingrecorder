//! Writes a generated recording with each candidate crash-safe method, kills the writer, and
//! measures what can be recovered. A throwaway tool, whose report compares the methods.

mod aac;
pub mod adts;
mod decode;
pub mod fmp4;
pub mod framed;
pub mod m4a;
pub mod measure;
mod method;
mod options;
mod power_cut;
pub mod progress;
pub mod report;
pub mod sound;

pub use aac::Aac;
pub use decode::{Decoded, decode};
pub use method::Method;
pub use options::{Command, USAGE, stops};
pub use power_cut::power_cut;
