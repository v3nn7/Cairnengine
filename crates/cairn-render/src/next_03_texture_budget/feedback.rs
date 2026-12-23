use super::TextureDesc;

/// Optional fragment feedback for group 2, binding 7.
pub const FEEDBACK_WGSL: &str = include_str!("mip_feedback.wgsl");

/// A single material map's readback. Samples count a 4x4 subsampling grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeedbackSlot {
    pub finest_mip: u32,
    pub samples: u32,
}

impl FeedbackSlot {
    pub const STRIDE: usize = 20;

    /// Initialize or reset a slot in the capture buffer. None disables a missing map.
    pub fn encode(desc: Option<TextureDesc>) -> [u8; Self::STRIDE] {
        let [width, height, levels] = desc.map_or([0; 3], |d| [d.width, d.height, d.levels]);
        let mut bytes = [0; Self::STRIDE];
        let (words, _) = bytes.as_chunks_mut::<4>();
        for (dst, word) in words.iter_mut().zip([width, height, levels, u32::MAX, 0]) {
            *dst = word.to_le_bytes();
        }
        bytes
    }

    /// Reject mismatched dimensions, truncated buffers and untouched slots.
    /// The caller must also match the material generation to the capture.
    pub fn decode(bytes: &[u8], desc: TextureDesc) -> Option<Self> {
        if bytes.len() != Self::STRIDE || bytes[..12] != Self::encode(Some(desc))[..12] {
            return None;
        }
        let finest_mip = u32::from_le_bytes(bytes[12..16].try_into().ok()?);
        let samples = u32::from_le_bytes(bytes[16..20].try_into().ok()?);
        (samples > 0 && finest_mip < desc.levels).then_some(Self {
            finest_mip,
            samples,
        })
    }
}
