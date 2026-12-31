//! Power: hyprstate's power policy map (`~/.config/hypr/power.conf`),
//! sensor picks, and overrides through `hyprstate power`.
use std::cell::RefCell;
use std::rc::Rc;

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::hyprstate::policy::{PowerPolicy, PowerProfile};
use crate::{AppState, AppWindow};

pub mod power_io;
pub mod sensors;

pub struct State {
    pub sensor_picks: sensors::SensorPicks,
}

impl State {
    pub fn new() -> Self {
        Self {
            sensor_picks: sensors::load_picks(),
        }
    }
}

/// Bind the page's callbacks and load the policy.
pub fn attach(ui: &AppWindow, state: &Rc<RefCell<AppState>>) {
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_policy_changed(move |key, index| {
            let ui = ui_weak.unwrap();
            save_profile(&ui, &state, &key, profile_at(index));
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_low_percent_changed(move |text| {
            let ui = ui_weak.unwrap();
            save_low_pct(&ui, &state, &text);
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_sensor_lid_changed(move |i| {
            let ui = ui_weak.unwrap();
            set_sensor_pick(&ui, &state, SensorKind::Lid, i);
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_sensor_ac_changed(move |i| {
            let ui = ui_weak.unwrap();
            set_sensor_pick(&ui, &state, SensorKind::Ac, i);
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_sensor_battery_changed(move |i| {
            let ui = ui_weak.unwrap();
            set_sensor_pick(&ui, &state, SensorKind::Battery, i);
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_override_set(move |profile| {
            let ui = ui_weak.unwrap();
            run_override(&ui, &state, profile.as_str());
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_override_clear(move || {
            let ui = ui_weak.unwrap();
            run_override(&ui, &state, "auto");
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_override_cycle(move || {
            let ui = ui_weak.unwrap();
            run_override(&ui, &state, "cycle");
        });
    }
    show_policy(ui, None, PercentField::ShowFile);
    refresh(ui, state);
}

/// The Power section was opened.
pub fn enter(ui: &AppWindow, state: &Rc<RefCell<AppState>>) {
    show_policy(ui, None, PercentField::ShowFile);
    refresh(ui, state);
}

/// A new hyprstate telemetry frame is in `state.hyprstate`.
pub fn on_telemetry_frame(ui: &AppWindow, state: &Rc<RefCell<AppState>>) {
    if ui.get_section() == crate::pages::POWER {
        refresh(ui, state);
    }
}

enum SensorKind {
    Lid,
    Ac,
    Battery,
}

fn profile_at(index: i32) -> PowerProfile {
    match index {
        0 => PowerProfile::PowerSaver,
        2 => PowerProfile::Performance,
        _ => PowerProfile::Balanced,
    }
}

fn profile_index(profile: PowerProfile) -> i32 {
    match profile {
        PowerProfile::PowerSaver => 0,
        PowerProfile::Balanced => 1,
        PowerProfile::Performance => 2,
    }
}

fn parse_low_pct(text: &str) -> Option<u8> {
    let n: i32 = text.trim().parse().ok()?;
    if (1..=50).contains(&n) {
        u8::try_from(n).ok()
    } else {
        None
    }
}

fn option_labels(options: &[sensors::SensorOption]) -> Vec<SharedString> {
    options
        .iter()
        .map(|o| SharedString::from(o.label.as_str()))
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PercentField {
    ShowFile,
    KeepTyped,
}

struct PolicyView {
    shown: Option<(PowerPolicy, u8)>,
    warning: String,
}

fn policy_view(
    loaded: Result<(PowerPolicy, u8, Vec<String>), String>,
    refused: Option<String>,
    percent: PercentField,
) -> PolicyView {
    let refusal = refused.map(|e| match &loaded {
        Ok((_, low_pct, _)) if percent == PercentField::KeepTyped => {
            format!("power.conf was not saved: {e}. It has battery-low-percent = {low_pct}.")
        }
        _ => format!("power.conf was not saved: {e}"),
    });
    let (shown, problems) = match loaded {
        Ok((policy, low_pct, warnings)) => (Some((policy, low_pct)), warnings),
        Err(e) => (
            None,
            vec![format!(
                "power.conf cannot be read, so its policy is not shown: {e}"
            )],
        ),
    };
    PolicyView {
        shown,
        warning: refusal
            .into_iter()
            .chain(problems)
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

fn show_policy(ui: &AppWindow, refused: Option<String>, percent: PercentField) {
    let view = policy_view(power_io::load(), refused, percent);
    ui.set_policy_readable(view.shown.is_some());
    ui.set_policy_warning(view.warning.into());
    let index = |pick: fn(&PowerPolicy) -> PowerProfile| {
        view.shown
            .as_ref()
            .map_or(-1, |(policy, _)| profile_index(pick(policy)))
    };
    ui.set_docked_ac_index(index(|policy| policy.docked_ac));
    ui.set_ac_index(index(|policy| policy.ac));
    ui.set_battery_index(index(|policy| policy.battery));
    ui.set_battery_low_index(index(|policy| policy.battery_low));
    let low_pct = view.shown.as_ref().map(|(_, low_pct)| *low_pct);
    if low_pct.is_none() || percent == PercentField::ShowFile {
        ui.set_low_percent(low_pct.map(|n| n.to_string()).unwrap_or_default().into());
    }
}

fn save_profile(ui: &AppWindow, state: &Rc<RefCell<AppState>>, key: &str, profile: PowerProfile) {
    let refused = power_io::save(key, profile.as_str()).err();
    show_saved(ui, state, refused, PercentField::ShowFile);
}

fn save_low_pct(ui: &AppWindow, state: &Rc<RefCell<AppState>>, text: &str) {
    let refused = match parse_low_pct(text) {
        Some(low_pct) => power_io::save("battery-low-percent", &low_pct.to_string()).err(),
        None => Some("battery-low-percent must be a number from 1 to 50".into()),
    };
    show_saved(ui, state, refused, PercentField::KeepTyped);
}

fn show_saved(
    ui: &AppWindow,
    state: &Rc<RefCell<AppState>>,
    refused: Option<String>,
    percent: PercentField,
) {
    ui.set_status_text(if refused.is_none() {
        "Wrote power.conf.".into()
    } else {
        "".into()
    });
    show_policy(ui, refused, percent);
    refresh(ui, state);
}

fn set_sensor_pick(ui: &AppWindow, state: &Rc<RefCell<AppState>>, kind: SensorKind, index: i32) {
    let picks = state.borrow().power.sensor_picks.clone();
    let reading = sensors::read(&picks);
    let mut next = picks;
    match kind {
        SensorKind::Lid => {
            next.lid = sensors::persist_from_index(&reading.lid_options, index);
        }
        SensorKind::Ac => {
            next.ac = sensors::persist_from_index(&reading.ac_options, index);
        }
        SensorKind::Battery => {
            next.battery = sensors::persist_from_index(&reading.battery_options, index);
        }
    }
    if let Err(e) = sensors::save_picks(&next) {
        ui.set_status_text(format!("sensors: {e}").into());
        return;
    }
    state.borrow_mut().power.sensor_picks = next;
    refresh(ui, state);
}

fn run_override(ui: &AppWindow, state: &Rc<RefCell<AppState>>, action: &str) {
    match power_io::apply_override(action) {
        Ok(()) => {
            ui.set_status_text(format!("power {action}").into());
            refresh(ui, state);
        }
        Err(e) => ui.set_status_text(e.into()),
    }
}

struct ResolutionSnap {
    reading: sensors::SensorReading,
    on_ac: bool,
    low_battery: bool,
    over: Option<String>,
    applied: String,
}

fn sample_resolution(state: &AppState) -> ResolutionSnap {
    let reading = sensors::read(&state.power.sensor_picks);
    let frame = &state.hyprstate;
    let on_ac = if frame.have_frame {
        frame.on_ac
    } else {
        reading.on_ac.unwrap_or(true)
    };
    let low_battery = if frame.have_frame {
        frame.low_battery
    } else {
        false
    };
    let over = power_io::override_profile();
    let applied = if frame.have_frame && !frame.applied_profile.is_empty() {
        frame.applied_profile.clone()
    } else if frame.have_frame {
        String::from("unavailable")
    } else {
        power_io::applied_profile().unwrap_or_else(|| "unavailable".into())
    };
    ResolutionSnap {
        reading,
        on_ac,
        low_battery,
        over,
        applied,
    }
}

fn refresh(ui: &AppWindow, state: &Rc<RefCell<AppState>>) {
    let picks = state.borrow().power.sensor_picks.clone();
    let live = state.borrow().hyprstate.clone();
    let snap = sample_resolution(&state.borrow());

    if live.have_frame {
        ui.set_now_lid(
            format!(
                "lid {} (daemon)",
                if live.lid_closed { "closed" } else { "open" }
            )
            .into(),
        );
        ui.set_now_ac(if snap.on_ac {
            "AC plugged (daemon)".into()
        } else {
            "on battery (daemon)".into()
        });
        ui.set_now_battery(if snap.low_battery {
            "battery low (daemon)".into()
        } else {
            "battery ok (daemon)".into()
        });
        ui.set_now_base(live.power_base.clone().into());
        ui.set_now_desired(live.desired_profile.clone().into());
    } else {
        ui.set_now_lid(
            format!(
                "lid {} ({})",
                if snap.reading.lid_closed {
                    "closed"
                } else {
                    "open"
                },
                snap.reading.lid_source
            )
            .into(),
        );
        ui.set_now_ac(match snap.reading.on_ac {
            Some(true) => format!("AC {} online", snap.reading.ac_source).into(),
            Some(false) => format!("on battery ({} offline)", snap.reading.ac_source).into(),
            None => "AC unknown — treated as plugged (desktop default)".into(),
        });
        ui.set_now_battery(match snap.reading.battery_pct {
            Some(pct) => format!("battery {} {pct:.0}%", snap.reading.battery_source).into(),
            None => format!("no battery ({})", snap.reading.battery_source).into(),
        });
        ui.set_now_base("waiting for hyprstate daemon…".into());
        ui.set_now_desired("—".into());
    }
    ui.set_now_applied(snap.applied.clone().into());
    ui.set_now_override(snap.over.clone().unwrap_or_else(|| "none".into()).into());

    ui.set_lid_sensors(ModelRc::new(VecModel::from(option_labels(
        &snap.reading.lid_options,
    ))));
    ui.set_ac_sensors(ModelRc::new(VecModel::from(option_labels(
        &snap.reading.ac_options,
    ))));
    ui.set_battery_sensors(ModelRc::new(VecModel::from(option_labels(
        &snap.reading.battery_options,
    ))));
    ui.set_lid_sensor_index(sensors::index_of(&snap.reading.lid_options, &picks.lid));
    ui.set_ac_sensor_index(sensors::index_of(&snap.reading.ac_options, &picks.ac));
    ui.set_battery_sensor_index(sensors::index_of(
        &snap.reading.battery_options,
        &picks.battery,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_save_shows_the_file_and_says_so() {
        let on_disk = PowerPolicy {
            ac: PowerProfile::Performance,
            ..Default::default()
        };
        let view = policy_view(
            Ok((on_disk.clone(), 22, Vec::new())),
            Some("the file is read-only".into()),
            PercentField::ShowFile,
        );
        assert_eq!(view.shown, Some((on_disk, 22)));
        assert_eq!(
            view.warning,
            "power.conf was not saved: the file is read-only"
        );
    }

    #[test]
    fn a_refused_percent_names_the_value_in_the_file() {
        let view = policy_view(
            Ok((PowerPolicy::default(), 9, Vec::new())),
            Some("battery-low-percent must be a number from 1 to 50".into()),
            PercentField::KeepTyped,
        );
        assert_eq!(
            view.warning,
            "power.conf was not saved: battery-low-percent must be a number from 1 to 50. It has battery-low-percent = 9."
        );
    }

    #[test]
    fn an_unreadable_file_shows_no_policy() {
        let view = policy_view(
            Err("Permission denied".into()),
            None,
            PercentField::ShowFile,
        );
        assert_eq!(view.shown, None);
        assert_eq!(
            view.warning,
            "power.conf cannot be read, so its policy is not shown: Permission denied"
        );
    }

    #[test]
    fn a_good_file_shows_its_policy_without_a_warning() {
        let view = policy_view(
            Ok((PowerPolicy::default(), 15, Vec::new())),
            None,
            PercentField::ShowFile,
        );
        assert_eq!(view.shown, Some((PowerPolicy::default(), 15)));
        assert_eq!(view.warning, "");
    }
}
