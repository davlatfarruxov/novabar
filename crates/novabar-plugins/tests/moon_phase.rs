//! End to end: build the example plugin to WebAssembly, install it in a
//! plugins folder, load it like the app does and drive it as a widget.

use std::path::PathBuf;
use std::process::Command;

use chrono::{Local, TimeZone, Utc};
use novabar_core::{SystemSnapshot, UpdateContext, WidgetBody, WidgetRegistry};

fn build_example() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target = root.join("target/plugin-tests");
    let status = Command::new(env!("CARGO"))
        .args(["build", "--release", "-q", "-p", "novabar-plugin-moon-phase", "--target", "wasm32-unknown-unknown"])
        .env("CARGO_TARGET_DIR", &target)
        .current_dir(&root)
        .status()
        .expect("run cargo");
    assert!(status.success(), "building the example plugin failed (is the wasm32-unknown-unknown target installed?)");
    target.join("wasm32-unknown-unknown/release/novabar_plugin_moon_phase.wasm")
}

#[test]
fn moon_phase_plugin_end_to_end() {
    let wasm = build_example();
    let dir = std::env::temp_dir().join(format!("novabar-plugins-{}", std::process::id()));
    let pkg = dir.join("moon-phase");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::copy(&wasm, pkg.join("widget.wasm")).unwrap();
    std::fs::copy(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins/moon-phase/plugin.json"), pkg.join("plugin.json"))
        .unwrap();
    // A broken neighbour must not stop the good plugin from loading.
    let broken = dir.join("broken");
    std::fs::create_dir_all(&broken).unwrap();
    std::fs::write(broken.join("plugin.json"), "{}").unwrap();

    let mut reg = WidgetRegistry::new();
    let (loaded, failed) = novabar_plugins::load_dir(&mut reg, &dir);
    assert_eq!(loaded, ["plugin.examples.moon-phase"]);
    assert_eq!(failed.len(), 1);
    let d = reg.descriptor("plugin.examples.moon-phase").unwrap();
    assert!(d.description.contains("no network or system access"), "{}", d.description);

    let mut w = reg.create("plugin.examples.moon-phase", &serde_json::Value::Null).unwrap();
    let snap = SystemSnapshot::default();
    // Full moon of 2024-04-23 23:49 UTC.
    let full = Utc.with_ymd_and_hms(2024, 4, 23, 23, 49, 0).unwrap().with_timezone(&Local);
    w.update(&UpdateContext { now: full, system: &snap });
    let v = w.view();
    assert_eq!(v.value, "Full moon");
    assert_eq!(v.compact, "100%");
    let WidgetBody::List(l) = &v.body else { panic!("{v:?}") };
    assert_eq!(l.items[2].secondary, "New");
    assert!(l.items[3].text.contains("left"), "waning soon after full in the north: {:?}", l.items[3]);
    w.configure(&serde_json::json!({"hemisphere": "south"})).unwrap();
    w.update(&UpdateContext { now: full + chrono::Duration::days(2), system: &snap });
    let WidgetBody::List(l) = w.view().body else { panic!() };
    assert!(l.items[3].text.contains("right"), "mirrored in the south: {:?}", l.items[3]);
    assert!(w.configure(&serde_json::json!({"hemisphere": "west"})).is_err());

    // Many updates stay fast in the interpreter.
    let t = std::time::Instant::now();
    for i in 0..200 {
        w.update(&UpdateContext { now: full + chrono::Duration::hours(i), system: &snap });
    }
    let per_call = t.elapsed() / 200;
    assert!(per_call < std::time::Duration::from_millis(20), "{per_call:?} per update");
    eprintln!("moon-phase update: {per_call:?} per call");
    std::fs::remove_dir_all(&dir).ok();
}
