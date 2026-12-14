use crate::signs::BUCKETS;

pub(crate) const BIAS: i32 = -50;
pub(crate) static WEIGHTS: &[u8; BUCKETS] = include_bytes!("signs.bin");
