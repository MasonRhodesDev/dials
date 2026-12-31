use std::fs::{self, File, Permissions};
use std::io::{self, ErrorKind, Write};
use std::path::Path;

use super::sensors::hypr_dir;
use crate::hyprstate::policy::{PowerPolicy, PowerProfile, parse_directive, parse_power_policy};

pub fn load() -> Result<(PowerPolicy, u8, Vec<String>), String> {
    let text = read_conf(&hypr_dir()?.join("power.conf"))?;
    Ok(parse_power_policy(&text))
}

pub fn save(key: &str, value: &str) -> Result<(), String> {
    save_to(&hypr_dir()?.join("power.conf"), key, value)
}

fn read_conf(path: &Path) -> Result<String, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e.to_string()),
    }
}

fn save_to(path: &Path, key: &str, value: &str) -> Result<(), String> {
    let body = set_directive(&read_conf(path)?, key, value);
    let (target, permissions) = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => (path.to_path_buf(), None),
        Err(e) => return Err(e.to_string()),
        Ok(_) => {
            let target =
                fs::canonicalize(path).map_err(|e| format!("its link cannot be followed: {e}"))?;
            let metadata = fs::metadata(&target).map_err(|e| e.to_string())?;
            (target, Some(metadata.permissions()))
        }
    };
    if permissions.as_ref().is_some_and(Permissions::readonly) {
        return Err("the file is read-only".into());
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    replace_file(&target, &body, permissions).map_err(|e| e.to_string())
}

fn replace_file(target: &Path, body: &str, permissions: Option<Permissions>) -> io::Result<()> {
    let mut tmp = target.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = Path::new(&tmp);
    let _ = fs::remove_file(tmp);
    let written = File::create_new(tmp).and_then(|mut file| {
        if let Some(permissions) = permissions {
            file.set_permissions(permissions)?;
        }
        file.write_all(body.as_bytes())?;
        file.sync_all()?;
        fs::rename(tmp, target)
    });
    if written.is_err() {
        let _ = fs::remove_file(tmp);
    }
    written
}

fn set_directive(existing: &str, key: &str, value: &str) -> String {
    let line_end = if existing.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut lines: Vec<&str> = existing.split_inclusive('\n').collect();
    let directive = format!("#@ {key} = {value}");
    let current = lines
        .iter()
        .rposition(|line| parse_directive(line).is_some_and(|(found, _)| found == key));
    if let Some(at) = current {
        let kept_end = &lines[at][lines[at].trim_end_matches(['\r', '\n']).len()..];
        let replaced = format!("{directive}{kept_end}");
        lines[at] = &replaced;
        return lines.concat();
    }
    let mut out = existing.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push_str(line_end);
    }
    out.push_str(&directive);
    out.push_str(line_end);
    out
}

pub fn override_profile() -> Option<String> {
    let text = fs::read_to_string(hypr_dir().ok()?.join("power-override")).ok()?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::PathBuf;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("dials-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn conf(&self) -> PathBuf {
            self.0.join("power.conf")
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(&self.0)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn save_keeps_a_file_that_is_not_utf8() {
        let dir = Scratch::new("power-not-utf8");
        let original = b"# caf\xe9\n#@ ac = performance\n#@ lid-grace = 10\n";
        fs::write(dir.conf(), original).unwrap();
        assert!(save_to(&dir.conf(), "ac", "balanced").is_err());
        assert_eq!(fs::read(dir.conf()).unwrap(), original);
    }

    #[test]
    fn save_refuses_a_path_it_cannot_read() {
        let dir = Scratch::new("power-unreadable");
        fs::create_dir(dir.conf()).unwrap();
        assert!(read_conf(&dir.conf()).is_err());
        assert!(save_to(&dir.conf(), "ac", "balanced").is_err());
        assert_eq!(dir.names(), ["power.conf"]);
    }

    #[test]
    fn save_creates_a_missing_file() {
        let dir = Scratch::new("power-missing");
        let path = dir.0.join("hypr/power.conf");
        assert_eq!(read_conf(&path), Ok(String::new()));
        assert_eq!(save_to(&path, "battery-low-percent", "20"), Ok(()));
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "#@ battery-low-percent = 20\n"
        );
    }

    #[test]
    fn save_keeps_settings_that_changed_on_disk() {
        let dir = Scratch::new("power-changed");
        fs::write(dir.conf(), "#@ ac = balanced\n#@ battery = balanced\n").unwrap();
        fs::write(dir.conf(), "#@ ac = balanced\n#@ battery = performance\n").unwrap();
        save_to(&dir.conf(), "ac", "power-saver").unwrap();
        assert_eq!(
            fs::read_to_string(dir.conf()).unwrap(),
            "#@ ac = power-saver\n#@ battery = performance\n"
        );
    }

    #[test]
    fn save_writes_through_a_link_and_keeps_the_mode() {
        let dir = Scratch::new("power-link");
        let target = dir.0.join("shared.conf");
        fs::write(&target, "#@ ac = balanced\n").unwrap();
        fs::set_permissions(&target, Permissions::from_mode(0o640)).unwrap();
        symlink("shared.conf", dir.conf()).unwrap();
        save_to(&dir.conf(), "ac", "performance").unwrap();
        assert_eq!(fs::read_link(dir.conf()).unwrap(), Path::new("shared.conf"));
        assert_eq!(
            fs::read_to_string(&target).unwrap(),
            "#@ ac = performance\n"
        );
        assert_eq!(mode(&target), 0o640);
        assert_eq!(dir.names(), ["power.conf", "shared.conf"]);
    }

    #[test]
    fn save_keeps_a_link_to_a_missing_file() {
        let dir = Scratch::new("power-dangling");
        symlink("gone.conf", dir.conf()).unwrap();
        assert!(save_to(&dir.conf(), "ac", "performance").is_err());
        assert_eq!(fs::read_link(dir.conf()).unwrap(), Path::new("gone.conf"));
        assert_eq!(dir.names(), ["power.conf"]);
    }

    #[test]
    fn save_refuses_a_read_only_file() {
        let dir = Scratch::new("power-read-only");
        fs::write(dir.conf(), "#@ ac = balanced\n").unwrap();
        fs::set_permissions(dir.conf(), Permissions::from_mode(0o444)).unwrap();
        assert!(save_to(&dir.conf(), "ac", "performance").is_err());
        assert_eq!(
            fs::read_to_string(dir.conf()).unwrap(),
            "#@ ac = balanced\n"
        );
        assert_eq!(mode(&dir.conf()), 0o444);
    }

    #[test]
    fn set_directive_changes_only_the_line_it_sets() {
        for case in include_str!("power_conf_cases.txt").lines() {
            let text = unescape(case);
            for key in ["docked-ac", "battery-low"] {
                let out = set_directive(&text, key, "performance");
                let is_key = |line: &&str| parse_directive(line).is_some_and(|(k, _)| k == key);
                let lines = |text: &str| -> Vec<String> {
                    let ended = if text.is_empty() || text.ends_with('\n') {
                        text.to_string()
                    } else {
                        format!("{text}\n")
                    };
                    ended
                        .split_inclusive('\n')
                        .filter(|line| !is_key(line))
                        .map(str::to_string)
                        .collect()
                };
                assert_eq!(lines(&out), lines(&text), "{case}");
                assert_eq!(set_directive(&out, key, "performance"), out, "{case}");
                let (policy, _, _) = parse_power_policy(&out);
                let set = match key {
                    "docked-ac" => policy.docked_ac,
                    _ => policy.battery_low,
                };
                assert_eq!(set, PowerProfile::Performance, "{case}");
            }
        }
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
        let mut out = String::new();
        for case in include_str!("power_conf_cases.txt").lines() {
            let text = unescape(case);
            let (_, _, warnings) = parse_power_policy(&text);
            out.push_str(&format!("conf {case}\n"));
            for warning in warnings {
                out.push_str(&format!("warn {}\n", warning.escape_default()));
            }
            for (key, value) in [("ac", "power-saver"), ("battery-low-percent", "33")] {
                let saved = set_directive(&text, key, value);
                out.push_str(&format!("save {}\n", saved.escape_default()));
            }
        }
        out
    }

    #[test]
    fn power_conf_reads_and_writes_match_recorded_output() {
        assert_eq!(transcript(), include_str!("power_conf_recorded.txt"));
    }
}
