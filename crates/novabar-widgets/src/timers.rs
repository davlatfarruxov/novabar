//! Stopwatch, Countdown and Pomodoro widgets.

use std::time::Duration;

use chrono::{DateTime, Local};
use novabar_core::registry::WidgetFactory;
use novabar_core::{
    ActionOutcome, ConfigError, ConfigField, ConfigFieldKind, ControlButton, ControlsView, Health,
    Notification, UpdateContext, UpdateTrigger, Widget, WidgetAction, WidgetBody, WidgetCategory,
    WidgetDescriptor, WidgetSize, WidgetView,
};
use serde::{Deserialize, Serialize};

use crate::media::{ICON_NEXT, ICON_PAUSE, ICON_PLAY};
use crate::timer::{hms, system_clock, Clock, Countdown as Engine, Stopwatch as Watch};

const ICON_RESET: &str = "M4.5 12a7.5 7.5 0 1 0 2.2-5.3 M4.5 4.5v4h4";
const ICON_PLUS: &str = "M12 6v12 M6 12h12";
const MINUTE: i64 = 60_000;
const MAX_MS: i64 = 24 * 60 * MINUTE;

fn btn(id: &str, icon: &str, label: &str, primary: bool) -> ControlButton {
    ControlButton { id: id.into(), icon: icon.into(), label: label.into(), enabled: true, primary }
}

fn play_pause(running: bool) -> ControlButton {
    if running {
        btn("toggle", ICON_PAUSE, "Pause", true)
    } else {
        btn("toggle", ICON_PLAY, "Start", true)
    }
}

fn no_options(config: &serde_json::Value, what: &str) -> Result<(), ConfigError> {
    match config {
        serde_json::Value::Null => Ok(()),
        serde_json::Value::Object(m) if m.is_empty() => Ok(()),
        _ => Err(ConfigError::Invalid(format!("{what} takes no options"))),
    }
}

// ---- Stopwatch -----------------------------------------------------------------

pub static STOPWATCH: WidgetDescriptor = WidgetDescriptor {
    kind: "productivity.stopwatch",
    name: "Stopwatch",
    category: WidgetCategory::Productivity,
    description: "Start, pause and reset. Keeps running while NovaBar is closed.",
    default_size: WidgetSize::Medium,
    icon: "M12 21a8 8 0 1 0 0-16a8 8 0 1 0 0 16 M12 9v4l2.5 1.5 M10 2.5h4 M12 2.5V5",
};

pub const STOPWATCH_FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &STOPWATCH, create: || Box::new(Stopwatch::new(system_clock)) };

pub struct Stopwatch {
    clock: Clock,
    watch: Watch,
    now: i64,
}

impl Stopwatch {
    pub fn new(clock: Clock) -> Self {
        Self { clock, watch: Watch::default(), now: clock() }
    }
}

impl Widget for Stopwatch {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &STOPWATCH
    }
    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::Interval(Duration::from_secs(1))
    }
    fn update(&mut self, _ctx: &UpdateContext<'_>) {
        self.now = (self.clock)();
    }
    fn view(&self) -> WidgetView {
        let t = hms(self.watch.elapsed(self.now), false);
        let running = self.watch.running();
        WidgetView {
            compact: t.clone(),
            title: "Stopwatch".into(),
            health: Health::Normal,
            body: WidgetBody::Controls(ControlsView {
                headline: t,
                subline: if running { "Running".into() } else if self.watch.elapsed(self.now) > 0 { "Paused".into() } else { "Ready".into() },
                caption: String::new(),
                buttons: vec![btn("reset", ICON_RESET, "Reset", false), play_pause(running)],
                level: None,
            }),
            ..Default::default()
        }
    }
    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        no_options(config, "stopwatch")
    }
    fn config(&self) -> serde_json::Value {
        serde_json::Value::Null
    }
    fn state(&self) -> Option<serde_json::Value> {
        serde_json::to_value(self.watch).ok()
    }
    fn restore_state(&mut self, state: &serde_json::Value) -> Result<(), ConfigError> {
        let mut w: Watch = serde_json::from_value(state.clone())?;
        w.accumulated_ms = w.accumulated_ms.clamp(0, 100 * MAX_MS);
        self.watch = w;
        Ok(())
    }
    fn on_action(&mut self, action: &WidgetAction) -> ActionOutcome {
        let now = (self.clock)();
        self.now = now;
        match action {
            WidgetAction::Named(id) if id == "toggle" => self.watch.toggle(now),
            WidgetAction::Named(id) if id == "reset" => self.watch = Watch::default(),
            _ => return ActionOutcome::NONE,
        }
        ActionOutcome::STATE
    }
}

// ---- Countdown -----------------------------------------------------------------

pub static COUNTDOWN: WidgetDescriptor = WidgetDescriptor {
    kind: "productivity.countdown",
    name: "Countdown",
    category: WidgetCategory::Productivity,
    description: "A timer that notifies you when it reaches zero. +1 min while it runs.",
    default_size: WidgetSize::Medium,
    icon: "M7 3.5h10 M7 20.5h10 M8 3.5c0 4.5 8 5 8 8.5s-8 4-8 8.5 M16 3.5c0 4.5-8 5-8 8.5s8 4 8 8.5",
};

pub const COUNTDOWN_FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &COUNTDOWN, create: || Box::new(Countdown::new(system_clock)) };

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CountdownConfig {
    pub minutes: f64,
    pub label: String,
}

impl Default for CountdownConfig {
    fn default() -> Self {
        Self { minutes: 10.0, label: String::new() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct CountdownState {
    engine: Engine,
    done: bool,
}

pub struct Countdown {
    clock: Clock,
    config: CountdownConfig,
    state: CountdownState,
    now: i64,
    pending: Option<Notification>,
    dirty: bool,
}

impl Countdown {
    pub fn new(clock: Clock) -> Self {
        let config = CountdownConfig::default();
        let state = CountdownState { engine: Engine::new((config.minutes * MINUTE as f64) as i64), done: false };
        Self { clock, config, state, now: clock(), pending: None, dirty: false }
    }

    fn duration_ms(&self) -> i64 {
        (self.config.minutes * MINUTE as f64) as i64
    }

    fn label(&self) -> &str {
        if self.config.label.is_empty() {
            "Countdown"
        } else {
            &self.config.label
        }
    }
}

impl Widget for Countdown {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &COUNTDOWN
    }
    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::Interval(Duration::from_secs(1))
    }
    fn update(&mut self, _ctx: &UpdateContext<'_>) {
        self.now = (self.clock)();
        if self.state.engine.finish_if_due(self.now) {
            self.state.done = true;
            self.dirty = true;
            self.pending = Some(Notification { title: novabar_core::t!("{} finished", novabar_core::i18n::tr_str(self.label())), body: novabar_core::t!("Time is up.").into() });
        }
    }
    fn view(&self) -> WidgetView {
        let e = &self.state.engine;
        let t = hms(e.remaining(self.now), true);
        let status = if self.state.done {
            "Done"
        } else if e.running() {
            "Running"
        } else if e.remaining(self.now) < e.duration_ms {
            "Paused"
        } else {
            "Ready"
        };
        let mut buttons = vec![btn("reset", ICON_RESET, "Reset", false), play_pause(e.running())];
        buttons[1].enabled = !self.state.done;
        buttons.push(btn("plus", ICON_PLUS, "Add a minute", false));
        WidgetView {
            compact: if self.state.done { "Done".into() } else { t.clone() },
            title: self.label().into(),
            health: if self.state.done { Health::Warning } else { Health::Normal },
            body: WidgetBody::Controls(ControlsView {
                headline: t,
                subline: status.into(),
                caption: String::new(),
                buttons,
                level: Some(e.progress(self.now)),
            }),
            ..Default::default()
        }
    }
    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        let mut c: CountdownConfig = serde_json::from_value(config.clone())?;
        c.label = c.label.trim().chars().take(40).collect();
        if !c.minutes.is_finite() || !(1.0..=600.0).contains(&c.minutes) {
            return Err(ConfigError::Invalid("minutes must be 1-600".into()));
        }
        let changed = c.minutes != self.config.minutes;
        self.config = c;
        if changed && !self.state.engine.running() {
            self.state = CountdownState { engine: Engine::new(self.duration_ms()), done: false };
        }
        Ok(())
    }
    fn config(&self) -> serde_json::Value {
        serde_json::to_value(&self.config).expect("countdown config serializes")
    }
    fn config_schema(&self) -> Vec<ConfigField> {
        vec![
            ConfigField { key: "minutes", label: "Minutes", kind: ConfigFieldKind::Number { min: 1.0, max: 600.0, step: 1.0 } },
            ConfigField { key: "label", label: "Label", kind: ConfigFieldKind::Text { placeholder: "e.g. Tea", max_len: 40 } },
        ]
    }
    fn state(&self) -> Option<serde_json::Value> {
        serde_json::to_value(self.state).ok()
    }
    fn restore_state(&mut self, state: &serde_json::Value) -> Result<(), ConfigError> {
        let mut s: CountdownState = serde_json::from_value(state.clone())?;
        s.engine = s.engine.sanitized(MAX_MS);
        self.state = s;
        Ok(())
    }
    fn on_action(&mut self, action: &WidgetAction) -> ActionOutcome {
        let now = (self.clock)();
        self.now = now;
        match action {
            WidgetAction::Named(id) if id == "toggle" && !self.state.done => self.state.engine.toggle(now),
            WidgetAction::Named(id) if id == "reset" => {
                self.state = CountdownState { engine: Engine::new(self.duration_ms()), done: false };
            }
            WidgetAction::Named(id) if id == "plus" => {
                if self.state.done {
                    self.state = CountdownState { engine: Engine::new(MINUTE), done: false };
                } else {
                    self.state.engine.add(MINUTE, MAX_MS);
                }
            }
            _ => return ActionOutcome::NONE,
        }
        ActionOutcome::STATE
    }
    fn take_notification(&mut self) -> Option<Notification> {
        self.pending.take()
    }
    fn take_state_changed(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }
}

// ---- Pomodoro ------------------------------------------------------------------

pub static POMODORO: WidgetDescriptor = WidgetDescriptor {
    kind: "productivity.pomodoro",
    name: "Pomodoro",
    category: WidgetCategory::Productivity,
    description: "Focus sessions with short and long breaks, and a notification at each change.",
    default_size: WidgetSize::Medium,
    icon: "M12 21a7.5 7.5 0 1 0 0-15a7.5 7.5 0 1 0 0 15 M12 6V3 M12 6l-3-2 M12 6l3-2",
};

pub const POMODORO_FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &POMODORO, create: || Box::new(Pomodoro::new(system_clock)) };

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PomodoroConfig {
    pub focus: f64,
    pub short_break: f64,
    pub long_break: f64,
    pub rounds: f64,
    pub auto_start: bool,
}

impl Default for PomodoroConfig {
    fn default() -> Self {
        Self { focus: 25.0, short_break: 5.0, long_break: 15.0, rounds: 4.0, auto_start: false }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    #[default]
    Focus,
    ShortBreak,
    LongBreak,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct PomodoroState {
    phase: Phase,
    engine: Engine,
    /// Focus sessions completed in the current round set.
    completed: u32,
    /// Focus sessions completed today.
    today: u32,
    day: String,
}

pub struct Pomodoro {
    clock: Clock,
    config: PomodoroConfig,
    state: PomodoroState,
    now: i64,
    pending: Option<Notification>,
    dirty: bool,
}

impl Pomodoro {
    pub fn new(clock: Clock) -> Self {
        let config = PomodoroConfig::default();
        let mut p = Self { clock, config, state: PomodoroState::default(), now: clock(), pending: None, dirty: false };
        p.state.engine = Engine::new(p.phase_ms(Phase::Focus));
        p
    }

    fn phase_ms(&self, phase: Phase) -> i64 {
        let m = match phase {
            Phase::Focus => self.config.focus,
            Phase::ShortBreak => self.config.short_break,
            Phase::LongBreak => self.config.long_break,
        };
        (m * MINUTE as f64) as i64
    }

    /// Move to the next phase; `completed_focus` when a focus session ended
    /// naturally (skipping a session does not count it).
    fn advance(&mut self, completed_focus: bool, now: i64) {
        let rounds = self.config.rounds as u32;
        let next = match self.state.phase {
            Phase::Focus => {
                if completed_focus {
                    self.state.completed += 1;
                    self.state.today += 1;
                }
                if completed_focus && self.state.completed % rounds == 0 { Phase::LongBreak } else { Phase::ShortBreak }
            }
            Phase::ShortBreak | Phase::LongBreak => Phase::Focus,
        };
        if next == Phase::Focus && self.state.phase == Phase::LongBreak {
            self.state.completed = 0;
        }
        self.state.phase = next;
        self.state.engine = Engine::new(self.phase_ms(next));
        if self.config.auto_start {
            self.state.engine.start(now);
        }
    }

    fn phase_label(&self) -> String {
        match self.state.phase {
            Phase::Focus => novabar_core::t!("Focus · {} of {}", self.state.completed + 1, self.config.rounds as u32),
            Phase::ShortBreak => "Short break".into(),
            Phase::LongBreak => "Long break".into(),
        }
    }
}

impl Widget for Pomodoro {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &POMODORO
    }
    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::Interval(Duration::from_secs(1))
    }
    fn update(&mut self, ctx: &UpdateContext<'_>) {
        self.now = (self.clock)();
        let today = day_key(ctx.now);
        if self.state.day != today {
            if !self.state.day.is_empty() {
                self.state.today = 0;
            }
            self.state.day = today;
            self.dirty = true;
        }
        if self.state.engine.finish_if_due(self.now) {
            let was = self.state.phase;
            self.advance(true, self.now);
            let mins = self.phase_ms(self.state.phase) / MINUTE;
            self.pending = Some(match was {
                Phase::Focus => Notification {
                    title: novabar_core::t!("Focus session done").into(),
                    body: novabar_core::t!("Take a {}-minute break.", mins),
                },
                _ => Notification { title: novabar_core::t!("Break over").into(), body: novabar_core::tn!("Back to focus for {} minute.", "Back to focus for {} minutes.", mins) },
            });
            self.dirty = true;
        }
    }
    fn view(&self) -> WidgetView {
        let e = &self.state.engine;
        let t = hms(e.remaining(self.now), true);
        let short = match self.state.phase {
            Phase::Focus => novabar_core::i18n::tr("Focus"),
            _ => novabar_core::i18n::tr("Break"),
        };
        WidgetView {
            compact: format!("{short} {t}"),
            title: "Pomodoro".into(),
            health: Health::Normal,
            body: WidgetBody::Controls(ControlsView {
                headline: t,
                subline: self.phase_label(),
                caption: match self.state.today {
                    0 => String::new(),
                    n => novabar_core::tn!("{} session today", "{} sessions today", n),
                },
                buttons: vec![btn("reset", ICON_RESET, "Reset", false), play_pause(e.running()), btn("skip", ICON_NEXT, "Skip", false)],
                level: Some(e.progress(self.now)),
            }),
            ..Default::default()
        }
    }
    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        let c: PomodoroConfig = serde_json::from_value(config.clone())?;
        let ok = |v: f64, lo: f64, hi: f64| v.is_finite() && (lo..=hi).contains(&v);
        if !ok(c.focus, 1.0, 180.0) || !ok(c.short_break, 1.0, 60.0) || !ok(c.long_break, 1.0, 120.0) || !ok(c.rounds, 1.0, 12.0) {
            return Err(ConfigError::Invalid("durations must be 1-180 min, rounds 1-12".into()));
        }
        let changed = c != self.config;
        self.config = PomodoroConfig { rounds: c.rounds.round(), ..c };
        if changed && !self.state.engine.running() {
            self.state.engine = Engine::new(self.phase_ms(self.state.phase));
        }
        Ok(())
    }
    fn config(&self) -> serde_json::Value {
        serde_json::to_value(self.config).expect("pomodoro config serializes")
    }
    fn config_schema(&self) -> Vec<ConfigField> {
        let n = |min, max| ConfigFieldKind::Number { min, max, step: 1.0 };
        vec![
            ConfigField { key: "focus", label: "Focus (min)", kind: n(1.0, 180.0) },
            ConfigField { key: "short_break", label: "Short break (min)", kind: n(1.0, 60.0) },
            ConfigField { key: "long_break", label: "Long break (min)", kind: n(1.0, 120.0) },
            ConfigField { key: "rounds", label: "Sessions before long break", kind: n(1.0, 12.0) },
            ConfigField { key: "auto_start", label: "Start next phase automatically", kind: ConfigFieldKind::Bool },
        ]
    }
    fn state(&self) -> Option<serde_json::Value> {
        serde_json::to_value(&self.state).ok()
    }
    fn restore_state(&mut self, state: &serde_json::Value) -> Result<(), ConfigError> {
        let mut s: PomodoroState = serde_json::from_value(state.clone())?;
        s.engine = s.engine.sanitized(MAX_MS);
        s.day = s.day.chars().take(10).collect();
        self.state = s;
        Ok(())
    }
    fn on_action(&mut self, action: &WidgetAction) -> ActionOutcome {
        let now = (self.clock)();
        self.now = now;
        match action {
            WidgetAction::Named(id) if id == "toggle" => self.state.engine.toggle(now),
            WidgetAction::Named(id) if id == "reset" => {
                self.state.phase = Phase::Focus;
                self.state.completed = 0;
                self.state.engine = Engine::new(self.phase_ms(Phase::Focus));
            }
            WidgetAction::Named(id) if id == "skip" => {
                let auto = self.config.auto_start;
                let running = self.state.engine.running();
                self.config.auto_start = running; // keep running state across a skip
                self.advance(false, now);
                self.config.auto_start = auto;
            }
            _ => return ActionOutcome::NONE,
        }
        ActionOutcome::STATE
    }
    fn take_notification(&mut self) -> Option<Notification> {
        self.pending.take()
    }
    fn take_state_changed(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }
}

pub(crate) fn day_key(now: DateTime<Local>) -> String {
    now.format("%Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use novabar_core::SystemSnapshot;
    use std::cell::Cell;

    thread_local! {
        static NOW: Cell<i64> = const { Cell::new(1_000_000) };
    }
    fn fake() -> i64 {
        NOW.with(Cell::get)
    }
    fn advance(ms: i64) {
        NOW.with(|n| n.set(n.get() + ms));
    }
    fn tick(w: &mut dyn Widget) {
        let snap = SystemSnapshot::default();
        w.update(&UpdateContext { now: Local::now(), system: &snap });
    }
    fn controls(v: &WidgetView) -> &ControlsView {
        match &v.body {
            WidgetBody::Controls(c) => c,
            _ => panic!("controls body"),
        }
    }
    fn press(w: &mut dyn Widget, id: &str) -> ActionOutcome {
        w.on_action(&WidgetAction::Named(id.into()))
    }

    #[test]
    fn stopwatch_runs_pauses_and_survives_restart() {
        let mut s = Stopwatch::new(fake);
        assert_eq!(press(&mut s, "toggle"), ActionOutcome::STATE);
        advance(65_000);
        tick(&mut s);
        assert_eq!(s.view().compact, "01:05");
        let saved = s.state().unwrap();
        let mut restored = Stopwatch::new(fake);
        restored.restore_state(&saved).unwrap();
        advance(5_000);
        tick(&mut restored);
        assert_eq!(restored.view().compact, "01:10", "kept running while 'closed'");
        press(&mut restored, "toggle");
        advance(60_000);
        tick(&mut restored);
        assert_eq!(controls(&restored.view()).subline, "Paused");
        press(&mut restored, "reset");
        assert_eq!(restored.view().compact, "00:00");
    }

    #[test]
    fn countdown_notifies_once_and_persists_finish() {
        let mut c = Countdown::new(fake);
        c.configure(&serde_json::json!({"minutes": 1, "label": "Tea"})).unwrap();
        assert_eq!(c.view().compact, "01:00");
        press(&mut c, "toggle");
        advance(30_000);
        tick(&mut c);
        assert_eq!(c.view().compact, "00:30");
        assert!(c.take_notification().is_none());
        advance(30_000);
        tick(&mut c);
        assert_eq!(c.take_notification().unwrap().title, "Tea finished");
        assert!(c.take_state_changed(), "finish is persisted");
        assert!(!c.take_state_changed());
        assert_eq!((c.view().compact.as_str(), c.view().health), ("Done", Health::Warning));
        advance(5_000);
        tick(&mut c);
        assert!(c.take_notification().is_none(), "only once");
        press(&mut c, "plus");
        assert_eq!(c.view().compact, "01:00", "+1 min after done starts a fresh minute");
        assert!(c.configure(&serde_json::json!({"minutes": 0})).is_err());
    }

    #[test]
    fn pomodoro_cycles_with_long_break() {
        let mut p = Pomodoro::new(fake);
        p.configure(&serde_json::json!({"focus": 1, "short_break": 1, "long_break": 2, "rounds": 2, "auto_start": true}))
            .unwrap();
        tick(&mut p);
        press(&mut p, "toggle");
        let mut phases = Vec::new();
        for _ in 0..4 {
            advance(2 * MINUTE + 1);
            tick(&mut p);
            phases.push((p.state.phase, p.take_notification().map(|n| n.title)));
        }
        assert_eq!(phases[0], (Phase::ShortBreak, Some("Focus session done".into())));
        assert_eq!(phases[1], (Phase::Focus, Some("Break over".into())));
        assert_eq!(phases[2], (Phase::LongBreak, Some("Focus session done".into())), "after 2 rounds");
        assert_eq!(phases[3].0, Phase::Focus);
        assert_eq!(p.state.today, 2);
        assert_eq!(controls(&p.view()).caption, "2 sessions today");
        // Skipping does not count a session.
        press(&mut p, "skip");
        assert_eq!((p.state.phase, p.state.today), (Phase::ShortBreak, 2));
    }

    #[test]
    fn restored_state_is_sanitized() {
        let mut c = Countdown::new(fake);
        c.restore_state(&serde_json::json!({"engine": {"duration_ms": -1, "remaining_ms": 9_000_000_000_000_000_000_i64, "end_at": null}, "done": false}))
            .unwrap();
        assert_eq!((c.state.engine.duration_ms, c.state.engine.remaining_ms), (0, MAX_MS), "clamped into range");
        assert!(c.restore_state(&serde_json::json!({"bogus": 1})).is_err(), "unknown fields rejected");
    }
}
