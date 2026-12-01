//! Records the microphone and the outputs to separate files, and reports how Windows behaved.
//! A throwaway tool: what it learns decides how the engine captures.

mod audio;
mod devices;
mod drift;
mod options;
mod report;
mod session;
mod tally;
mod wav;

pub use audio::{Audio, Stream};
pub use options::{Options, USAGE};
pub use session::run;
