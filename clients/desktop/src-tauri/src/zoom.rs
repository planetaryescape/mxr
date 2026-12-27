pub const ACTUAL: u16 = 100;
pub const STEPS: [u16; 8] = [80, 90, ACTUAL, 110, 125, 150, 175, 200];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zoom {
    In,
    Out,
    Actual,
}

impl Zoom {
    pub fn from(self, percent: u16) -> u16 {
        let [smallest, .., largest] = STEPS;
        match self {
            Self::Actual => ACTUAL,
            Self::In => STEPS
                .into_iter()
                .find(|step| *step > percent)
                .unwrap_or(largest),
            Self::Out => STEPS
                .into_iter()
                .rev()
                .find(|step| *step < percent)
                .unwrap_or(smallest),
        }
    }
}

pub fn scale(percent: u16) -> f64 {
    let [smallest, .., largest] = STEPS;
    f64::from(percent.clamp(smallest, largest)) / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_press_goes_one_step_and_stops_at_the_ends() {
        assert_eq!(Zoom::In.from(100), 110);
        assert_eq!(Zoom::In.from(200), 200);
        assert_eq!(Zoom::Out.from(100), 90);
        assert_eq!(Zoom::Out.from(80), 80);
        assert_eq!(Zoom::Actual.from(175), 100);
    }

    #[test]
    fn a_size_from_an_edited_file_stays_usable() {
        assert_eq!(scale(0), 0.8);
        assert_eq!(scale(900), 2.0);
        assert_eq!(Zoom::In.from(130), 150);
        assert_eq!(Zoom::Out.from(130), 125);
    }
}
