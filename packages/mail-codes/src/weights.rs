use crate::signs::BUCKETS;

pub(crate) const BIAS: i32 = -54;
pub(crate) static WEIGHTS: &[u8; BUCKETS] = include_bytes!("signs.bin");
