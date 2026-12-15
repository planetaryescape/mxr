pub(crate) const BUCKETS: usize = 1 << 15;
const KINDS: usize = 5;
const STAGES: usize = 10;
const NUMBERS: usize = 2;
const SCALE: f32 = 40.0;

const KIND_BIAS: [i32; KINDS] = [32, -90, -118, -60, 236];
const STAGE_BIAS: [i32; STAGES] = [68, 2, 15, 16, -47, 20, 68, -25, -90, -29];
const TIME_BIAS: [i32; 1] = [-194];
const NUMBER_BIAS: [i32; NUMBERS] = [-259, -329];

static KIND: &[u8; BUCKETS * KINDS] = include_bytes!("kinds.bin");
static STAGE: &[u8; BUCKETS * STAGES] = include_bytes!("stages.bin");
static TIME: &[u8; BUCKETS] = include_bytes!("times.bin");
static NUMBER: &[u8; BUCKETS * NUMBERS] = include_bytes!("numbers.bin");

/// Scores for: a parcel, a meal, goods the reader returns, goods the reader
/// sends, none of these.
pub(crate) fn kinds(signs: &[usize]) -> [f32; KINDS] {
    add(KIND, KIND_BIAS, signs)
}

/// Scores for each stage, in the order of `Stage::ALL`.
pub(crate) fn stages(signs: &[usize]) -> [f32; STAGES] {
    add(STAGE, STAGE_BIAS, signs)
}

/// Scores of a number as the tracking number and as the order number.
pub(crate) fn numbers(signs: &[usize]) -> [f32; NUMBERS] {
    add(NUMBER, NUMBER_BIAS, signs)
}

/// The score of a day or of hours as the time the parcel arrives.
pub(crate) fn times(signs: &[usize]) -> [f32; 1] {
    add(TIME, TIME_BIAS, signs)
}

fn add<const N: usize>(table: &[u8], bias: [i32; N], signs: &[usize]) -> [f32; N] {
    let mut total = bias;
    for sign in signs {
        for (total, weight) in total.iter_mut().zip(&table[sign * N..][..N]) {
            *total += i32::from(*weight as i8);
        }
    }
    total.map(|total| total as f32 / SCALE)
}
