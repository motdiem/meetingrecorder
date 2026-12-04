/// AAC frames as a file holds them, with what a decoder needs to read them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Aac {
    /// The AudioSpecificConfig of ISO/IEC 14496-3.
    pub config: Vec<u8>,
    /// Each a raw_data_block, which decodes to 1,024 samples.
    pub frames: Vec<Vec<u8>>,
}
