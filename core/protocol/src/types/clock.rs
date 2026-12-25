use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};

/// One clock time that a sentence beside it spells out. The sentence is
/// always 24-hour, for clients that print it as it is. A client that writes
/// times its own way rewrites every `text` it finds there. The day words
/// beside it are in the daemon's time zone, so keep the hour in that zone too.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ClockTimeData {
    /// "15:39", exactly as the sentence has it.
    pub text: String,
    /// The same moment, for a client that writes its own sentence.
    pub at: DateTime<Utc>,
}

impl ClockTimeData {
    pub fn list<Tz: TimeZone>(times: impl IntoIterator<Item = DateTime<Utc>>, tz: &Tz) -> Vec<Self>
    where
        Tz::Offset: std::fmt::Display,
    {
        let mut out: Vec<Self> = Vec::new();
        for at in times {
            let text = at.with_timezone(tz).format("%H:%M").to_string();
            if out.iter().all(|known| known.text != text) {
                out.push(Self { text, at });
            }
        }
        out
    }
}
