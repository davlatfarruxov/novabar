//! Pure placement math (unit-tested; no OS calls).

use novabar_core::DockEdge;
use novabar_windows::{MonitorInfo, PhysRect};

/// Window widths are rounded up to this many logical pixels so tiny text
/// changes (e.g. "9%" -> "10%") animate inside the window instead of
/// triggering an OS resize on every sample.
pub const WIDTH_BUCKET: f32 = 24.0;

pub fn bucket_width(w: f32) -> f32 {
    (w / WIDTH_BUCKET).ceil() * WIDTH_BUCKET
}

/// Physical window rectangle for a dock of `logical_w x logical_h` (which
/// includes `margin` of transparent shadow space on each side), centred
/// horizontally on the monitor's work area and placed `edge_offset` logical
/// pixels from the chosen edge (measured to the glass, not the window).
pub fn dock_rect(
    monitor: &MonitorInfo,
    logical_w: f32,
    logical_h: f32,
    margin: f32,
    edge: DockEdge,
    edge_offset: f32,
) -> PhysRect {
    let s = monitor.scale.max(0.5);
    let work = monitor.work_area;
    let w = (bucket_width(logical_w) * s).round() as i32;
    let h = (logical_h * s).round() as i32;
    let w = w.min(work.width().max(1));
    let left = work.left + (work.width() - w) / 2;
    let inset = ((edge_offset - margin) * s).round() as i32;
    let top = match edge {
        DockEdge::Top => work.top + inset,
        DockEdge::Bottom => work.bottom - h - inset,
    };
    PhysRect { left, top, right: left + w, bottom: top + h }
}

/// Pick the configured monitor: by stable id if it is connected, else by
/// index, else the primary (or first). The preference is kept, so the dock
/// returns to a display when it is reconnected.
pub fn choose_monitor(monitors: &[MonitorInfo], id: Option<u64>, index: Option<usize>) -> Option<MonitorInfo> {
    id.and_then(|id| monitors.iter().find(|m| m.id == id).copied())
        .or_else(|| index.and_then(|i| monitors.get(i).copied()))
        .or_else(|| monitors.iter().find(|m| m.primary).copied())
        .or_else(|| monitors.first().copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mon(scale: f32) -> MonitorInfo {
        MonitorInfo {
            id: 1,
            bounds: PhysRect { left: 0, top: 0, right: 2560, bottom: 1440 },
            work_area: PhysRect { left: 0, top: 0, right: 2560, bottom: 1392 },
            primary: true,
            scale,
        }
    }

    #[test]
    fn buckets() {
        assert_eq!(bucket_width(1.0), 24.0);
        assert_eq!(bucket_width(24.0), 24.0);
        assert_eq!(bucket_width(25.0), 48.0);
    }

    #[test]
    fn top_edge_centred_and_dpi_scaled() {
        let r = dock_rect(&mon(1.5), 400.0, 68.0, 14.0, DockEdge::Top, 8.0);
        assert_eq!(r.width(), 612); // bucket(400)=408 * 1.5
        assert_eq!(r.height(), 102);
        assert_eq!(r.left, (2560 - 612) / 2);
        // glass sits 8px below the work-area top: window top = (8-14)*1.5 = -9
        assert_eq!(r.top, -9);
    }

    #[test]
    fn bottom_edge_respects_taskbar_work_area() {
        let r = dock_rect(&mon(1.0), 400.0, 68.0, 14.0, DockEdge::Bottom, 8.0);
        assert_eq!(r.bottom, 1392 + 6);
        assert_eq!(r.height(), 68);
    }

    #[test]
    fn never_wider_than_work_area() {
        let r = dock_rect(&mon(1.0), 9000.0, 68.0, 14.0, DockEdge::Top, 8.0);
        assert_eq!(r.width(), 2560);
        assert_eq!(r.left, 0);
    }

    #[test]
    fn monitor_choice() {
        let mut second = mon(1.0);
        second.primary = false;
        second.id = 2;
        second.bounds.left = 2560;
        let list = [mon(1.0), second];
        assert_eq!(choose_monitor(&list, None, Some(1)), Some(second));
        assert_eq!(choose_monitor(&list, None, Some(7)), Some(list[0]), "stale index falls back to primary");
        assert_eq!(choose_monitor(&[], None, None), None);
        // Stable id wins even if the enumeration order changed.
        let reordered = [second, mon(1.0)];
        assert_eq!(choose_monitor(&reordered, Some(2), Some(1)), Some(second));
        // Disconnected preferred display: fall back, keep the preference.
        assert_eq!(choose_monitor(&[mon(1.0)], Some(2), None), Some(mon(1.0)));
    }
}
