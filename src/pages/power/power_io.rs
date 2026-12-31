use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::sensors::hypr_dir;
use crate::hyprstate::policy::{
    DEFAULT_BATTERY_LOW_PCT, PowerPolicy, PowerProfile, parse_directive, parse_power_policy,
};

pub fn power_conf_path() -> PathBuf {
    hypr_dir().join("power.conf")
}

pub fn power_override_path() -> PathBuf {
    hypr_dir().join("power-override")
}

pub fn load() -> (PowerPolicy, u8, Vec<String>) {
    match fs::read_to_string(power_conf_path()) {
        Ok(text) => parse_power_policy(&text),
        Err(_) => (PowerPolicy::default(), DEFAULT_BATTERY_LOW_PCT, Vec::new()),
    }
}

pub fn save(policy: &PowerPolicy, low_pct: u8) -> Result<(), String> {
    save_to(&power_conf_path(), policy, low_pct)
}

fn save_to(path: &Path, policy: &PowerPolicy, low_pct: u8) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let existing = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    let body = render(&existing, policy, low_pct);
    let tmp = path.with_extension("conf.tmp");
    fs::write(&tmp, body).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

pub fn override_profile() -> Option<String> {
    let text = fs::read_to_string(power_override_path()).ok()?;
    let word = text.split_whitespace().next()?;
    word.parse::<PowerProfile>()
        .ok()
        .map(|p| p.as_str().to_string())
}

/// `hyprstate power set <profile>|auto` or `hyprstate power cycle`.
/// Daemon stamps the override file; the GUI does not write it.
pub fn apply_override(action: &str) -> Result<(), String> {
    let mut cmd = std::process::Command::new("hyprstate");
    cmd.arg("power");
    if action == "cycle" {
        cmd.arg("cycle");
    } else {
        cmd.args(["set", action]);
    }
    let out = cmd.output().map_err(|e| format!("hyprstate: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let msg = err.trim();
    if msg.is_empty() {
        Err("hyprstate power failed".into())
    } else {
        Err(msg.to_string())
    }
}

pub fn applied_profile() -> Option<String> {
    let text = fs::read_to_string("/var/lib/hyprstate/profile").ok()?;
    let word = text.split_whitespace().next()?;
    word.parse::<PowerProfile>()
        .ok()
        .map(|p| p.as_str().to_string())
}

fn render(existing: &str, policy: &PowerPolicy, low_pct: u8) -> String {
    let mut kept = Vec::new();
    for line in existing.lines() {
        if let Some((key, _)) = parse_directive(line)
            && matches!(
                key,
                "docked-ac" | "ac" | "battery" | "battery-low" | "battery-low-percent"
            )
        {
            continue;
        }
        kept.push(line);
    }
    let mut out = String::new();
    if !existing.is_empty() && kept.iter().all(|l| l.is_empty()) {
        // fall through to directives only
    } else {
        for line in &kept {
            out.push_str(line);
            out.push('\n');
        }
        if !out.is_empty() && !out.ends_with("\n\n") {
            out.push('\n');
        }
    }
    out.push_str(&format!(
        "#@ docked-ac = {}\n#@ ac = {}\n#@ battery = {}\n#@ battery-low = {}\n#@ battery-low-percent = {low_pct}\n",
        policy.docked_ac.as_str(),
        policy.ac.as_str(),
        policy.battery.as_str(),
        policy.battery_low.as_str(),
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_replaces_known_keys_keeps_comments() {
        let existing = "# keep me\n#@ ac = performance\n#@ other = x\n";
        let mut policy = PowerPolicy::default();
        policy.ac = PowerProfile::PowerSaver;
        let out = render(existing, &policy, 20);
        assert!(out.contains("# keep me"));
        assert!(out.contains("#@ other = x"));
        assert!(out.contains("#@ ac = power-saver"));
        assert!(out.contains("#@ battery-low-percent = 20"));
        assert!(!out.contains("#@ ac = performance"));
    }

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dials-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn save_keeps_a_file_that_is_not_utf8() {
        let dir = scratch_dir("power-not-utf8");
        let path = dir.join("power.conf");
        let original = b"# caf\xe9\n#@ ac = performance\n#@ lid-grace = 10\n";
        fs::write(&path, original).unwrap();
        let saved = save_to(&path, &PowerPolicy::default(), 20);
        let after = fs::read(&path).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert!(saved.is_err());
        assert_eq!(after, original);
    }

    #[test]
    fn save_refuses_a_path_it_cannot_read() {
        let dir = scratch_dir("power-unreadable");
        let path = dir.join("power.conf");
        fs::create_dir(&path).unwrap();
        let saved = save_to(&path, &PowerPolicy::default(), 20);
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        fs::remove_dir_all(&dir).unwrap();
        assert!(saved.is_err());
        assert_eq!(names, ["power.conf"]);
    }

    #[test]
    fn save_creates_a_missing_file() {
        let dir = scratch_dir("power-missing");
        let path = dir.join("hypr/power.conf");
        let saved = save_to(&path, &PowerPolicy::default(), 20);
        let text = fs::read_to_string(&path);
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(saved, Ok(()));
        assert!(text.unwrap().contains("#@ battery-low-percent = 20"));
    }

    #[test]
    fn hyprstate_lid_and_keyboard_settings_are_known_and_kept() {
        let text = "#@ lid-grace = 10\n#@ lid-ac = defer\n#@ kbd = auto\n#@ kbd-idle = 30\n#@ kbd-dark-lux = 5\n";
        let (policy, low_pct, warnings) = parse_power_policy(text);
        assert_eq!(warnings, Vec::<String>::new());
        assert!(render(text, &policy, low_pct).starts_with(text));
    }

    fn unescape(text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some(at) = rest.find('\\') {
            out.push_str(&rest[..at]);
            rest = &rest[at + 1..];
            if let Some(hex) = rest.strip_prefix("u{") {
                let (code, tail) = hex.split_once('}').unwrap();
                out.push(char::from_u32(u32::from_str_radix(code, 16).unwrap()).unwrap());
                rest = tail;
            } else {
                out.push(match rest.as_bytes()[0] {
                    b'n' => '\n',
                    b'r' => '\r',
                    b't' => '\t',
                    other => panic!("unknown escape {other}"),
                });
                rest = &rest[1..];
            }
        }
        out.push_str(rest);
        out
    }

    fn transcript() -> String {
        let (edited, edited_pct, _) = parse_power_policy(
            "#@ docked-ac = performance\n#@ ac = balanced\n#@ battery = balanced\n#@ battery-low-percent = 33\n",
        );
        let mut out = String::new();
        for case in include_str!("power_conf_cases.txt").lines() {
            let text = unescape(case);
            let (policy, low_pct, warnings) = parse_power_policy(&text);
            out.push_str(&format!("conf {case}\n"));
            for warning in warnings {
                out.push_str(&format!("warn {}\n", warning.escape_default()));
            }
            let same = render(&text, &policy, low_pct);
            let changed = render(&text, &edited, edited_pct);
            out.push_str(&format!("same {}\n", same.escape_default()));
            out.push_str(&format!("edit {}\n", changed.escape_default()));
        }
        out
    }

    #[test]
    fn power_conf_reads_and_writes_match_recorded_output() {
        assert_eq!(transcript(), include_str!("power_conf_recorded.txt"));
    }
}
