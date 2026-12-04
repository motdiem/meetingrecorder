//! What a power cut can leave of a file.

/// Only the first `flushed` bytes are sure to be on the disk. Returns the file with what came
/// after them cut off, then zeroed, as Windows can leave a file whose length was saved but not
/// its last data.
pub fn power_cut(file: &[u8], flushed: u64) -> [Vec<u8>; 2] {
    let flushed = usize::try_from(flushed)
        .unwrap_or(usize::MAX)
        .min(file.len());
    let mut zeroed = file.to_vec();
    zeroed[flushed..].fill(0);
    [file[..flushed].to_vec(), zeroed]
}
