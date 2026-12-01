//! Integration tests against the real Win32 APIs. They only build and run on
//! Windows (CI: `windows-latest`); on other hosts this file is empty.
#![cfg(windows)]

use novabar_windows as nw;

#[test]
fn credential_manager_roundtrip() {
    let name = format!("ci_test_{}", std::process::id());
    assert_eq!(nw::secret_get(&name), None);
    nw::secret_set(&name, "s3cr3t-value").unwrap();
    assert_eq!(nw::secret_get(&name).as_deref(), Some("s3cr3t-value"));
    nw::secret_set(&name, "replaced").unwrap();
    assert_eq!(nw::secret_get(&name).as_deref(), Some("replaced"));
    nw::secret_delete(&name).unwrap();
    assert_eq!(nw::secret_get(&name), None);
    nw::secret_delete(&name).unwrap(); // deleting twice is fine
}

#[test]
fn autostart_roundtrip_restores_previous_state() {
    let before = nw::autostart_enabled();
    nw::set_autostart(true).unwrap();
    assert!(nw::autostart_enabled());
    nw::set_autostart(false).unwrap();
    assert!(!nw::autostart_enabled());
    nw::set_autostart(false).unwrap(); // removing a missing value is fine
    if before {
        nw::set_autostart(true).unwrap();
    }
}

#[test]
fn monitors_are_enumerated_with_sane_geometry() {
    let list = nw::monitors();
    assert!(!list.is_empty(), "at least one display");
    assert!(list.iter().filter(|m| m.primary).count() == 1, "exactly one primary");
    assert!(list[0].primary, "primary sorted first");
    for m in &list {
        assert!(m.bounds.width() > 0 && m.bounds.height() > 0);
        assert!(m.bounds.covers(&m.work_area), "work area inside bounds");
        assert!((0.5..=5.0).contains(&m.scale));
    }
    let ids: std::collections::HashSet<u64> = list.iter().map(|m| m.id).collect();
    assert_eq!(ids.len(), list.len(), "monitor ids are unique");
    // Stable across calls.
    assert_eq!(nw::monitors().iter().map(|m| m.id).collect::<Vec<_>>(), list.iter().map(|m| m.id).collect::<Vec<_>>());
}

#[test]
fn single_instance_guard() {
    let first = nw::SingleInstance::acquire().expect("first instance");
    assert!(nw::SingleInstance::acquire().is_none(), "second instance refused");
    drop(first);
    assert!(nw::SingleInstance::acquire().is_some(), "released on drop");
}

#[test]
fn read_only_queries_do_not_panic() {
    let _ = nw::system_prefers_dark();
    let _ = nw::installed_dir();
    let _ = nw::foreground_is_fullscreen(0);
}
