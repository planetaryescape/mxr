use mxr_semantic::PowerState;

pub(crate) fn read() -> PowerState {
    #[cfg(target_os = "macos")]
    return macos::read();
    #[cfg(target_os = "linux")]
    return sysfs::read(std::path::Path::new("/sys/class/power_supply"));
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    return PowerState::Mains;
}

#[cfg(target_os = "macos")]
mod macos {
    use mxr_semantic::PowerState;
    use objc2_core_foundation::{
        CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType, Type,
    };
    use objc2_io_kit::{
        IOPSCopyPowerSourcesInfo, IOPSCopyPowerSourcesList, IOPSGetPowerSourceDescription,
    };

    type Source = CFDictionary<CFString, CFType>;

    pub(super) fn read() -> PowerState {
        sources()
            .iter()
            .find(|source| text(source, "Type").as_deref() == Some("InternalBattery"))
            .filter(|battery| {
                text(battery, "Power Source State").as_deref() == Some("Battery Power")
            })
            .map_or(PowerState::Mains, |battery| PowerState::Battery {
                percent: percent(battery),
            })
    }

    #[expect(
        unsafe_code,
        reason = "Apple documents the list as power source handles from this snapshot, and each description as a dictionary with string keys"
    )]
    fn sources() -> Vec<CFRetained<Source>> {
        let Some(snapshot) = IOPSCopyPowerSourcesInfo() else {
            return Vec::new();
        };
        let Some(list) = (unsafe { IOPSCopyPowerSourcesList(Some(&snapshot)) }) else {
            return Vec::new();
        };
        let list: CFRetained<CFArray<CFType>> = unsafe { CFRetained::cast_unchecked(list) };
        list.iter()
            .filter_map(|handle| unsafe {
                IOPSGetPowerSourceDescription(Some(&snapshot), Some(&handle))
            })
            .map(|description| unsafe { CFRetained::cast_unchecked(description.retain()) })
            .collect()
    }

    fn percent(battery: &Source) -> Option<u8> {
        let current = number(battery, "Current Capacity")?;
        let max = number(battery, "Max Capacity").filter(|max| *max > 0)?;
        u8::try_from((current * 100 / max).clamp(0, 100)).ok()
    }

    fn text(source: &Source, key: &'static str) -> Option<String> {
        let value = source.get(&CFString::from_static_str(key))?;
        Some(value.downcast_ref::<CFString>()?.to_string())
    }

    fn number(source: &Source, key: &'static str) -> Option<i64> {
        let value = source.get(&CFString::from_static_str(key))?;
        value.downcast_ref::<CFNumber>()?.as_i64()
    }
}

#[cfg(target_os = "linux")]
mod sysfs {
    use mxr_semantic::PowerState;
    use std::path::Path;

    pub(super) fn read(root: &Path) -> PowerState {
        let Ok(supplies) = std::fs::read_dir(root) else {
            return PowerState::Mains;
        };
        let mut discharging = false;
        let mut charges = Vec::new();
        for supply in supplies.flatten().map(|entry| entry.path()) {
            match field(&supply, "type").as_deref() {
                Some("Mains") if field(&supply, "online").as_deref() == Some("1") => {
                    return PowerState::Mains;
                }
                Some("Battery") if field(&supply, "scope").as_deref() != Some("Device") => {
                    discharging |= field(&supply, "status").as_deref() == Some("Discharging");
                    charges.extend(
                        field(&supply, "capacity").and_then(|charge| charge.parse::<u32>().ok()),
                    );
                }
                _ => {}
            }
        }
        if !discharging {
            return PowerState::Mains;
        }
        let percent = u32::try_from(charges.len())
            .ok()
            .and_then(|count| charges.iter().sum::<u32>().checked_div(count))
            .and_then(|percent| u8::try_from(percent).ok());
        PowerState::Battery { percent }
    }

    fn field(supply: &Path, name: &str) -> Option<String> {
        std::fs::read_to_string(supply.join(name))
            .ok()
            .map(|value| value.trim().to_string())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn supplies(entries: &[(&str, &[(&str, &str)])]) -> tempfile::TempDir {
            let root = tempfile::tempdir().expect("power supply folder");
            for (name, fields) in entries {
                let supply = root.path().join(name);
                std::fs::create_dir(&supply).expect("power supply");
                for (field, value) in *fields {
                    std::fs::write(supply.join(field), format!("{value}\n")).expect("field");
                }
            }
            root
        }

        const BATTERY: &[(&str, &str)] = &[
            ("type", "Battery"),
            ("status", "Discharging"),
            ("capacity", "42"),
        ];

        #[test]
        fn a_discharging_laptop_battery_reports_its_charge() {
            let root = supplies(&[
                ("AC", &[("type", "Mains"), ("online", "0")]),
                ("BAT0", BATTERY),
            ]);
            assert_eq!(read(root.path()), PowerState::Battery { percent: Some(42) });
        }

        #[test]
        fn a_connected_charger_wins_over_a_battery_that_still_discharges() {
            let root = supplies(&[
                ("AC", &[("type", "Mains"), ("online", "1")]),
                ("BAT0", BATTERY),
            ]);
            assert_eq!(read(root.path()), PowerState::Mains);
        }

        #[test]
        fn a_battery_that_does_not_discharge_is_mains_power() {
            for status in ["Charging", "Full", "Not charging", "Unknown"] {
                let root = supplies(&[(
                    "BAT0",
                    &[("type", "Battery"), ("status", status), ("capacity", "10")],
                )]);
                assert_eq!(read(root.path()), PowerState::Mains, "{status}");
            }
        }

        #[test]
        fn two_batteries_report_their_average_charge() {
            let root = supplies(&[
                ("BAT0", BATTERY),
                (
                    "BAT1",
                    &[
                        ("type", "Battery"),
                        ("status", "Not charging"),
                        ("capacity", "98"),
                    ],
                ),
            ]);
            assert_eq!(read(root.path()), PowerState::Battery { percent: Some(70) });
        }

        #[test]
        fn a_mouse_battery_a_ups_and_no_supplies_are_mains_power() {
            let root = supplies(&[
                (
                    "hidpp_battery_0",
                    &[
                        ("type", "Battery"),
                        ("scope", "Device"),
                        ("status", "Discharging"),
                        ("capacity", "5"),
                    ],
                ),
                (
                    "ups",
                    &[
                        ("type", "UPS"),
                        ("status", "Discharging"),
                        ("capacity", "5"),
                    ],
                ),
            ]);
            assert_eq!(read(root.path()), PowerState::Mains);
            assert_eq!(read(&root.path().join("missing")), PowerState::Mains);
        }
    }
}
