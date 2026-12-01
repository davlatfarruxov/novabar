//! DESIGN FIXTURE — not part of the shipped app.
//!
//! Renders the dock with the real widgets fed a *synthetic* snapshot, to check
//! card layouts that cannot be produced on a machine without a GPU, sensors or
//! a media session (e.g. CI or a headless VM). Run:
//! `cargo run -p novabar-ui --example fixture`
//! `FIXTURE=accounts cargo run -p novabar-ui --example fixture` shows the
//! account widgets (Gmail, Calendar Events, Spotify) with synthetic replies.

use chrono::Local;
use novabar_core::host::LayoutEntry;
use novabar_core::*;
use novabar_ui::slint::{ComponentHandle, LogicalSize, Timer};

fn main() {
    let gib = 1u64 << 30;
    let snap = SystemSnapshot {
        cpu_percent: Metric::Value(23.0),
        cpu_cores: 16,
        cpu_temp_c: Metric::Value(67.0),
        gpu_percent: Metric::Value(58.0),
        gpu_name: Some("NVIDIA GeForce RTX 4070".into()),
        gpu_memory: Metric::Value(MemoryInfo { used_bytes: 5 * gib, total_bytes: 12 * gib }),
        gpu_temp_c: Metric::Value(71.0),
        disk: Metric::Value(DiskInfo { mount: "C:\\".into(), used_bytes: 610 * gib, total_bytes: 1000 * gib }),
        battery: Metric::Value(BatteryInfo { percent: Some(76), on_ac_power: Some(true), charging: true }),
        media: Metric::Value(Some(MediaInfo {
            title: "Fixture Track Title".into(),
            artist: "Sample Artist".into(),
            album: "Demo Album".into(),
            source: "Spotify".into(),
            state: PlaybackState::Playing,
            can_play_pause: true,
            can_next: true,
            can_previous: true,
        })),
        volume: Metric::Value(VolumeInfo { level: 0.42, muted: false }),
        brightness: Metric::Value(BrightnessInfo { percent: 70, source: BrightnessSource::Internal, writable: true }),
        ..Default::default()
    };
    let soon = |mins: i64| (Local::now() + chrono::Duration::minutes(mins)).to_rfc3339();
    let tomorrow = (Local::now().date_naive() + chrono::Duration::days(1)).format("%Y-%m-%d").to_string();
    let replies: Vec<(&str, serde_json::Value)> = vec![
        ("internet.gmail", serde_json::json!({"unread": 7, "recent": [
            {"from": "Sample Sender", "subject": "Fixture subject line one"},
            {"from": "Another Person", "subject": "Re: fixture thread"},
            {"from": "Newsletter", "subject": "Synthetic weekly digest"}]})),
        ("internet.calendar_events", serde_json::json!({"events": [
            {"title": "Fixture standup", "start": soon(-5), "end": soon(10), "all_day": false, "location": "Room 2"},
            {"title": "Design review", "start": soon(95), "end": soon(155), "all_day": false, "location": null},
            {"title": "Fixture offsite", "start": tomorrow, "end": tomorrow, "all_day": true, "location": null}]})),
        ("media.spotify", serde_json::json!({"track": {"title": "Fixture Track", "artist": "Sample Artist",
            "album": "Demo", "is_playing": true, "progress_ms": 70000, "duration_ms": 200000},
            "device": "Kitchen speaker", "notice": null})),
    ];
    let accounts = std::env::var("FIXTURE").as_deref() == Ok("accounts");
    let mut reg = WidgetRegistry::new();
    novabar_widgets::register_builtin(&mut reg).unwrap();
    let kinds: &[&str] = if accounts {
        &["internet.gmail", "internet.calendar_events", "media.spotify", "system.brightness"]
    } else {
        &["system.gpu", "system.cpu_temp", "system.gpu_temp", "system.battery", "media.now_playing", "media.volume"]
    };
    let entries: Vec<LayoutEntry> = kinds
        .iter()
        .map(|k| {
            let mut w = reg.create(k, &serde_json::Value::Null).unwrap();
            if let Some((_, reply)) = replies.iter().find(|(kind, _)| kind == k) {
                w.on_data(&Ok(reply.clone()));
            }
            for _ in 0..2 {
                w.update(&UpdateContext { now: Local::now(), system: &snap });
            }
            LayoutEntry { instance_id: (*k).into(), descriptor: w.descriptor(), size: w.descriptor().default_size, view: w.view() }
        })
        .collect();
    let ui = novabar_ui::DockWindow::new().unwrap();
    novabar_ui::apply_theme(&ui, &Theme::nova_dark());
    novabar_ui::set_layout(&ui, &entries);
    ui.set_hint("DESIGN FIXTURE".into());
    ui.set_expanded(true);
    // Size once the layout exists (after the window is shown).
    let weak = ui.as_weak();
    Timer::single_shot(std::time::Duration::from_millis(100), move || {
        if let Some(ui) = weak.upgrade() {
            let g = novabar_ui::dock_geometry(&ui, true);
            ui.window().set_size(LogicalSize::new(g.width, g.height));
        }
    });
    if let Ok(ms) = std::env::var("FIXTURE_EXIT_MS").map(|v| v.parse::<u64>().unwrap_or(4000)) {
        Timer::single_shot(std::time::Duration::from_millis(ms), || {
            let _ = novabar_ui::slint::quit_event_loop();
        });
    }
    ui.run().unwrap();
}
