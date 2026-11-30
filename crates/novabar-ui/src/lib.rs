//! Slint UI for NovaBar plus the glue that turns core view data into Slint
//! models. All Slint types live here so other crates never depend on Slint.

slint::include_modules!();

use novabar_core::host::LayoutEntry;
use novabar_core::{Health, Rgba, Theme, WidgetView};
use slint::{Color, ComponentHandle, Model, VecModel};

pub use slint;

/// Sparkline viewbox (must match `dock.slint`).
const SPARK_W: f32 = 100.0;
const SPARK_H: f32 = 32.0;
/// Keep the stroke inside the viewbox at extremes.
const SPARK_PAD: f32 = 1.5;

pub fn health_code(h: Health) -> i32 {
    match h {
        Health::Normal => 0,
        Health::Warning => 1,
        Health::Critical => 2,
        Health::Unsupported => 3,
        Health::Pending => 4,
    }
}

/// Build SVG path commands `(line, area)` for a sparkline of 0..=1 values.
/// Returns empty strings for fewer than two points.
pub fn sparkline_paths(values: &[f32]) -> (String, String) {
    if values.len() < 2 {
        return (String::new(), String::new());
    }
    let step = SPARK_W / (values.len() - 1) as f32;
    let y = |v: f32| {
        let v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        SPARK_PAD + (1.0 - v) * (SPARK_H - 2.0 * SPARK_PAD)
    };
    let mut line = String::with_capacity(values.len() * 14);
    for (i, v) in values.iter().enumerate() {
        let cmd = if i == 0 { 'M' } else { 'L' };
        line.push_str(&format!("{cmd}{:.2} {:.2} ", i as f32 * step, y(*v)));
    }
    let area = format!("{line}L{SPARK_W:.2} {SPARK_H:.2} L0 {SPARK_H:.2} Z");
    (line.trim_end().to_owned(), area)
}

fn apply_view(d: &mut WidgetData, v: &WidgetView) {
    let (line, area) = sparkline_paths(&v.history);
    d.compact = v.compact.as_str().into();
    d.title = v.title.as_str().into();
    d.value = v.value.as_str().into();
    d.detail = v.detail.as_str().into();
    d.progress = v.progress.unwrap_or(0.0);
    d.has_progress = v.progress.is_some();
    d.health = health_code(v.health);
    d.spark_line = line.into();
    d.spark_area = area.into();
}

pub fn widget_data(entry: &LayoutEntry) -> WidgetData {
    let mut d = WidgetData {
        instance_id: entry.instance_id.as_str().into(),
        icon: entry.descriptor.icon.into(),
        card_width: entry.size.card_width(),
        ..Default::default()
    };
    apply_view(&mut d, &entry.view);
    d
}

/// Replace the dock's widget list (structure changed).
pub fn set_layout(ui: &DockWindow, entries: &[LayoutEntry]) {
    let rows: Vec<WidgetData> = entries.iter().map(widget_data).collect();
    ui.set_widgets(std::rc::Rc::new(VecModel::from(rows)).into());
}

/// Update only the given rows in place; out-of-range rows are ignored.
/// Untouched rows are not re-rendered.
pub fn update_rows(ui: &DockWindow, rows: &[(usize, WidgetView)]) {
    let model = ui.get_widgets();
    for (row, view) in rows {
        if let Some(mut d) = model.row_data(*row) {
            apply_view(&mut d, view);
            model.set_row_data(*row, d);
        }
    }
}

fn color(c: Rgba) -> Color {
    Color::from_argb_u8(c.a, c.r, c.g, c.b)
}

pub fn apply_theme(ui: &DockWindow, theme: &Theme) {
    let p = ui.global::<Palette>();
    p.set_dark(theme.dark);
    p.set_surface(color(theme.surface));
    p.set_surface_raised(color(theme.surface_raised));
    p.set_border(color(theme.border));
    p.set_highlight(color(theme.highlight));
    p.set_shadow(color(theme.shadow));
    p.set_text(color(theme.text));
    p.set_text_muted(color(theme.text_muted));
    p.set_accent(color(theme.accent));
    p.set_accent_alt(color(theme.accent_alt));
    p.set_warning(color(theme.warning));
    p.set_critical(color(theme.critical));
    p.set_track(color(theme.track));
}

/// Logical size of the dock surface (glass + shadow margin) for a state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DockGeometry {
    pub width: f32,
    pub height: f32,
}

pub fn dock_geometry(ui: &DockWindow, expanded: bool) -> DockGeometry {
    let m = ui.get_margin();
    let (w, h) = if expanded {
        (ui.get_expanded_width().max(ui.get_compact_width()), ui.get_expanded_height())
    } else {
        (ui.get_compact_width(), ui.get_compact_height())
    };
    DockGeometry { width: w + 2.0 * m, height: h + 2.0 * m }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparkline_shapes() {
        assert_eq!(sparkline_paths(&[]), (String::new(), String::new()));
        assert_eq!(sparkline_paths(&[0.5]), (String::new(), String::new()));
        let (line, area) = sparkline_paths(&[0.0, 1.0]);
        assert_eq!(line, "M0.00 30.50 L100.00 1.50");
        assert!(area.starts_with(&line));
        assert!(area.ends_with("Z"));
        // Non-finite values are clamped instead of producing NaN path data.
        let (line, _) = sparkline_paths(&[f32::NAN, 2.0]);
        assert!(!line.contains("NaN"));
    }

    #[test]
    fn health_codes_match_slint_contract() {
        assert_eq!(health_code(Health::Normal), 0);
        assert_eq!(health_code(Health::Warning), 1);
        assert_eq!(health_code(Health::Critical), 2);
        assert_eq!(health_code(Health::Unsupported), 3);
        assert_eq!(health_code(Health::Pending), 4);
    }
}
