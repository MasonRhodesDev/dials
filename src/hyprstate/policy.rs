use std::str::FromStr;

pub const DEFAULT_BATTERY_LOW_PCT: u8 = 15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerProfile {
    PowerSaver,
    Balanced,
    Performance,
}

impl PowerProfile {
    pub fn as_str(self) -> &'static str {
        match self {
            PowerProfile::PowerSaver => "power-saver",
            PowerProfile::Balanced => "balanced",
            PowerProfile::Performance => "performance",
        }
    }
}

impl FromStr for PowerProfile {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "power-saver" => Ok(PowerProfile::PowerSaver),
            "balanced" => Ok(PowerProfile::Balanced),
            "performance" => Ok(PowerProfile::Performance),
            _ => Err(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowerPolicy {
    pub docked_ac: PowerProfile,
    pub ac: PowerProfile,
    pub battery: PowerProfile,
    pub battery_low: PowerProfile,
}

impl Default for PowerPolicy {
    fn default() -> Self {
        PowerPolicy {
            docked_ac: PowerProfile::Balanced,
            ac: PowerProfile::Balanced,
            battery: PowerProfile::PowerSaver,
            battery_low: PowerProfile::PowerSaver,
        }
    }
}

pub fn parse_directive(line: &str) -> Option<(&str, &str)> {
    let rest = line
        .strip_prefix("#@")
        .or_else(|| line.strip_prefix("--@"))?;
    let (key, val) = rest.split_once('=')?;
    let (key, val) = (key.trim(), val.trim());
    let key_ok = key.starts_with(|c: char| c.is_ascii_lowercase())
        && key.chars().all(|c| c.is_ascii_lowercase() || c == '-');
    (key_ok && !val.is_empty()).then_some((key, val))
}

pub fn parse_power_policy(text: &str) -> (PowerPolicy, u8, Vec<String>) {
    let mut policy = PowerPolicy::default();
    let mut low_pct = DEFAULT_BATTERY_LOW_PCT;
    let mut lid = "present";
    let mut warnings = Vec::new();

    for line in text.lines().filter(|line| line.starts_with("#@")) {
        let Some((key, val)) = parse_directive(line) else {
            warnings.push(format!("ignoring malformed directive: {line:?}"));
            continue;
        };
        let slot = match key {
            "docked-ac" => &mut policy.docked_ac,
            "ac" => &mut policy.ac,
            "battery" => &mut policy.battery,
            "battery-low" => &mut policy.battery_low,
            "battery-low-percent" => {
                match val.parse::<i64>() {
                    Ok(n) => low_pct = n.clamp(1, 50) as u8,
                    Err(_) => warnings.push(format!("bad battery-low-percent {val:?}")),
                }
                continue;
            }
            "lid" => {
                match val {
                    "present" | "absent" => lid = val,
                    _ => warnings.push(format!(
                        "lid must be present|absent, got {val:?} \u{2014} using {lid}"
                    )),
                }
                continue;
            }
            "lid-grace" | "lid-ac" | "kbd" | "kbd-idle" | "kbd-dark-lux" => continue,
            other => {
                warnings.push(format!("unknown directive {other:?}"));
                continue;
            }
        };
        match val.parse() {
            Ok(profile) => *slot = profile,
            Err(()) => warnings.push(format!(
                "{key} must be one of power-saver|balanced|performance, got {val:?} \u{2014} using {}",
                slot.as_str()
            )),
        }
    }
    (policy, low_pct, warnings)
}
