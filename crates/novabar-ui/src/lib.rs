//! Slint UI for NovaBar plus the glue that turns core view data into Slint
//! models. All Slint types live here so other crates never depend on Slint.

slint::include_modules!();

use std::rc::Rc;

use novabar_core::i18n::tr_str;
use novabar_core::host::{InstanceInfo, LayoutEntry};
use novabar_core::{
    ConfigFieldKind, Health, Rgba, Theme, WidgetBody, WidgetCategory, WidgetDescriptor,
    WidgetSize, WidgetView,
};
use slint::{Color, ComponentHandle, Model, ModelRc, SharedString, VecModel};

pub use slint;

/// Sparkline viewbox (must match `components.slint`).
const SPARK_W: f32 = 100.0;
const SPARK_H: f32 = 32.0;
/// Keep the stroke inside the viewbox at extremes.
const SPARK_PAD: f32 = 1.5;
/// Gap between dock cards (must match `Metrics.card-spacing`).
pub const CARD_SPACING: f32 = 8.0;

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

fn model<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    ModelRc::from(Rc::new(VecModel::from(rows)))
}

/// Apply `rows` to an existing model without recreating its UI elements when
/// the row identities (by `key`) are unchanged: only rows that differ are
/// replaced, so per-row UI state (open panels, hover, focus) survives.
/// Returns a new model when the row set or order changed.
fn sync_model<T: Clone + PartialEq + 'static>(
    current: &ModelRc<T>,
    rows: Vec<T>,
    key: impl Fn(&T) -> SharedString,
) -> Option<ModelRc<T>> {
    let same_shape = current.row_count() == rows.len()
        && rows.iter().enumerate().all(|(i, r)| current.row_data(i).is_some_and(|c| key(&c) == key(r)));
    if !same_shape {
        return Some(model(rows));
    }
    for (i, r) in rows.into_iter().enumerate() {
        if current.row_data(i).as_ref() != Some(&r) {
            current.set_row_data(i, r);
        }
    }
    None
}

fn apply_view(d: &mut WidgetData, v: &WidgetView) {
    let (line, area) = sparkline_paths(&v.history);
    // Whole static strings ("Charging", "Not available") are translated here;
    // widgets translate composed text themselves. User text is never translated.
    d.compact = tr_str(&v.compact).into();
    d.title = tr_str(&v.title).into();
    d.value = tr_str(&v.value).into();
    d.detail = tr_str(&v.detail).into();
    d.progress = v.progress.unwrap_or(0.0);
    d.has_progress = v.progress.is_some();
    d.health = health_code(v.health);
    d.spark_line = line.into();
    d.spark_area = area.into();
    match &v.body {
        WidgetBody::Metric => d.body = 0,
        WidgetBody::Calendar(c) => {
            d.body = 1;
            d.cal_title = c.title.as_str().into();
            d.cal_weekdays = model(c.weekdays.iter().map(|w| SharedString::from(w.as_str())).collect());
            d.cal_days = model(
                c.days
                    .iter()
                    .map(|x| CalDayData { label: x.label.as_str().into(), in_month: x.in_month, today: x.today })
                    .collect(),
            );
        }
        WidgetBody::List(l) => {
            d.body = 2;
            d.items = model(
                l.items
                    .iter()
                    .map(|i| ListItemData {
                        id: i.id,
                        text: i.text.as_str().into(),
                        done: i.done,
                        secondary: tr_str(&i.secondary).into(),
                    })
                    .collect(),
            );
            d.placeholder = tr_str(&l.placeholder).into();
            d.can_add = l.can_add && !l.readonly;
            d.readonly = l.readonly;
        }
        WidgetBody::Text(t) => {
            d.body = 3;
            d.text = t.text.as_str().into();
            d.placeholder = tr_str(&t.placeholder).into();
        }
        WidgetBody::Controls(c) => {
            d.body = 4;
            d.headline = tr_str(&c.headline).into();
            d.subline = tr_str(&c.subline).into();
            d.caption = tr_str(&c.caption).into();
            d.buttons = model(
                c.buttons
                    .iter()
                    .map(|b| ControlButtonData {
                        id: b.id.as_str().into(),
                        icon: b.icon.as_str().into(),
                        label: tr_str(&b.label).into(),
                        enabled: b.enabled,
                        primary: b.primary,
                    })
                    .collect(),
            );
            d.level = c.level.unwrap_or(0.0);
            d.has_level = c.level.is_some();
        }
    }
}

pub fn view_data(descriptor: &WidgetDescriptor, size: WidgetSize, id: &str, view: &WidgetView) -> WidgetData {
    let mut d = WidgetData {
        instance_id: id.into(),
        icon: descriptor.icon.into(),
        card_width: size.card_width(),
        ..Default::default()
    };
    apply_view(&mut d, view);
    d
}

pub fn widget_data(entry: &LayoutEntry) -> WidgetData {
    view_data(entry.descriptor, entry.size, &entry.instance_id, &entry.view)
}

/// Replace the dock's widget list (structure changed).
pub fn set_layout(ui: &DockWindow, entries: &[LayoutEntry]) {
    ui.set_widgets(model(entries.iter().map(widget_data).collect()));
}

/// Update only the given rows in place; out-of-range rows are ignored.
/// Untouched rows are not re-rendered.
pub fn update_rows(ui: &DockWindow, rows: &[(usize, WidgetView)]) {
    let m = ui.get_widgets();
    for (row, view) in rows {
        if let Some(mut d) = m.row_data(*row) {
            apply_view(&mut d, view);
            m.set_row_data(*row, d);
        }
    }
}

/// Card widths of the dock's current rows, for drag-and-drop math.
pub fn card_widths(ui: &DockWindow) -> Vec<f32> {
    ui.get_widgets().iter().map(|d| d.card_width).collect()
}

// ---- drag and drop -------------------------------------------------------

/// Where the dragged card would land: the row it should occupy after the move.
///
/// `widths` are the card widths in dock order, `from` the dragged row and
/// `ghost_left` the dragged card's current left edge in the cards row's
/// coordinates. The decision uses the ghost's centre against the centres of
/// the other cards, which feels natural for mixed card widths.
pub fn drop_row(widths: &[f32], spacing: f32, from: usize, ghost_left: f32) -> usize {
    if widths.is_empty() || from >= widths.len() {
        return 0;
    }
    let centre = ghost_left + widths[from] / 2.0;
    let mut x = 0.0;
    let mut target = 0;
    for (i, w) in widths.iter().enumerate() {
        if i != from && centre > x + w / 2.0 {
            target += 1;
        }
        x += w + spacing;
    }
    target
}

/// X position (in the cards row) of the insertion marker for moving `from` to
/// row `to`. Returns `None` when the drop would not change anything.
pub fn drop_marker_x(widths: &[f32], spacing: f32, from: usize, to: usize) -> Option<f32> {
    if from >= widths.len() || to == from {
        return None;
    }
    // Lay out the other cards, find the gap the dragged card would fill.
    let others: Vec<f32> = widths.iter().enumerate().filter(|(i, _)| *i != from).map(|(_, w)| *w).collect();
    let mut x = 0.0;
    let mut slots = vec![-spacing / 2.0];
    for w in &others {
        x += w + spacing;
        slots.push(x - spacing / 2.0);
    }
    // Express it in the *current* layout coordinates (dragged card still present).
    let gap_x = slots.get(to).copied()?;
    let shift = if to > from { widths[from] + spacing } else { 0.0 };
    Some((gap_x + shift).max(0.0))
}

// ---- gallery -------------------------------------------------------------

pub fn size_index(s: WidgetSize) -> i32 {
    match s {
        WidgetSize::Small => 0,
        WidgetSize::Medium => 1,
        WidgetSize::Large => 2,
    }
}

pub fn size_from_index(i: i32) -> WidgetSize {
    match i {
        0 => WidgetSize::Small,
        2 => WidgetSize::Large,
        _ => WidgetSize::Medium,
    }
}

pub fn category_index(c: WidgetCategory) -> i32 {
    WidgetCategory::ALL.iter().position(|x| *x == c).map_or(-1, |i| i as i32)
}

pub fn category_from_index(i: i32) -> Option<WidgetCategory> {
    usize::try_from(i).ok().and_then(|i| WidgetCategory::ALL.get(i).copied())
}

fn config_fields(info: &InstanceInfo, secret_set: &dyn Fn(&str) -> bool) -> Vec<ConfigFieldData> {
    info.schema
        .iter()
        .map(|f| {
            let current = info.config.get(f.key);
            let mut d = ConfigFieldData { key: f.key.into(), label: tr_str(f.label).into(), ..Default::default() };
            match &f.kind {
                ConfigFieldKind::Bool => {
                    d.kind = 0;
                    d.bool_value = current.and_then(|v| v.as_bool()).unwrap_or(false);
                }
                ConfigFieldKind::Choice(options) => {
                    d.kind = 1;
                    let cur = current.and_then(|v| v.as_str()).unwrap_or("");
                    d.choice_labels = model(options.iter().map(|(_, l)| SharedString::from(tr_str(l))).collect());
                    d.choice_values = model(options.iter().map(|(v, _)| SharedString::from(*v)).collect());
                    d.choice_index = options.iter().position(|(v, _)| *v == cur).unwrap_or(0) as i32;
                }
                ConfigFieldKind::Number { min, max, step } => {
                    d.kind = 2;
                    d.number_value = current.and_then(|v| v.as_f64()).unwrap_or(*min) as f32;
                    d.min = *min as f32;
                    d.max = *max as f32;
                    d.step = *step as f32;
                }
                ConfigFieldKind::Text { placeholder, .. } => {
                    d.kind = 3;
                    d.text_value = current.and_then(|v| v.as_str()).unwrap_or("").into();
                    d.placeholder = tr_str(placeholder).into();
                }
                ConfigFieldKind::Secret { hint } => {
                    // Only whether a key exists is shown, never its value.
                    d.kind = 4;
                    d.secret_set = secret_set(f.key);
                    d.hint = tr_str(hint).into();
                }
                ConfigFieldKind::Account { hint } => {
                    d.kind = 5;
                    d.secret_set = secret_set(f.key);
                    d.hint = tr_str(hint).into();
                }
            }
            d
        })
        .collect()
}

pub fn set_instances(g: &GalleryWindow, instances: &[InstanceInfo], secret_set: &dyn Fn(&str) -> bool) {
    let n = instances.len();
    let rows = instances
        .iter()
        .enumerate()
        .map(|(i, info)| InstanceData {
            instance_id: info.instance_id.as_str().into(),
            name: tr_str(info.descriptor.name).into(),
            icon: info.descriptor.icon.into(),
            size: size_index(info.size),
            visible: info.visible,
            fields: model(config_fields(info, secret_set)),
            first: i == 0,
            last: i + 1 == n,
        })
        .collect();
    if let Some(m) = sync_model(&g.get_instances(), rows, |r: &InstanceData| r.instance_id.clone()) {
        g.set_instances(m);
    }
}

/// One catalog tile's inputs.
pub struct CatalogEntry<'a> {
    pub descriptor: &'static WidgetDescriptor,
    pub preview: Option<&'a WidgetView>,
    pub in_dock: usize,
}

pub fn set_catalog(g: &GalleryWindow, entries: &[CatalogEntry<'_>]) {
    let rows = entries
        .iter()
        .map(|e| {
            let d = e.descriptor;
            let fallback = WidgetView { title: tr_str(d.name).into(), health: Health::Pending, ..Default::default() };
            CatalogItem {
                kind: d.kind.into(),
                name: tr_str(d.name).into(),
                description: tr_str(d.description).into(),
                category_label: tr_str(d.category.label()).into(),
                icon: d.icon.into(),
                preview: view_data(d, d.default_size, d.kind, e.preview.unwrap_or(&fallback)),
                in_dock: e.in_dock as i32,
            }
        })
        .collect();
    if let Some(m) = sync_model(&g.get_catalog(), rows, |r: &CatalogItem| r.kind.clone()) {
        g.set_catalog(m);
    }
}

pub fn set_categories(g: &GalleryWindow, counts: &[(i32, &str, usize)]) {
    let rows = counts
        .iter()
        .map(|(index, label, count)| CategoryData { index: *index, label: tr_str(label).into(), count: *count as i32 })
        .collect();
    if let Some(m) = sync_model(&g.get_categories(), rows, |r: &CategoryData| r.label.clone()) {
        g.set_categories(m);
    }
}

// ---- theme ---------------------------------------------------------------

fn color(c: Rgba) -> Color {
    Color::from_argb_u8(c.a, c.r, c.g, c.b)
}

fn apply_palette(p: &Palette<'_>, theme: &Theme) {
    p.set_font_family(ui_font_family().into());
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

/// The UI font: the Windows system font when its file is installed, otherwise
/// the bundled Inter (a missing family would leave the software renderer
/// without any font at all).
pub fn ui_font_family() -> &'static str {
    static FAMILY: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    FAMILY.get_or_init(|| {
        #[cfg(windows)]
        {
            let fonts = std::env::var_os("WINDIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| "C:\\Windows".into())
                .join("Fonts");
            if fonts.join("SegUIVar.ttf").exists() {
                return "Segoe UI Variable Text";
            }
            if fonts.join("segoeui.ttf").exists() {
                return "Segoe UI";
            }
        }
        "Inter"
    })
}

pub fn apply_theme(ui: &DockWindow, theme: &Theme) {
    apply_palette(&ui.global::<Palette>(), theme);
}

pub fn apply_gallery_theme(g: &GalleryWindow, theme: &Theme) {
    apply_palette(&g.global::<Palette>(), theme);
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

    const W: [f32; 4] = [100.0, 100.0, 200.0, 100.0];

    #[test]
    fn drop_row_uses_centres() {
        // Cards: 0..100 (centre 50), 108..208 (158), 216..416 (316), 424..524 (474).
        // Dragging card 0 (width 100): ghost centre = left + 50.
        assert_eq!(drop_row(&W, 8.0, 0, 0.0), 0, "not moved");
        assert_eq!(drop_row(&W, 8.0, 0, 100.0), 0, "centre 150 has not passed 158");
        assert_eq!(drop_row(&W, 8.0, 0, 120.0), 1, "centre 170 passed card 1");
        assert_eq!(drop_row(&W, 8.0, 0, 300.0), 2, "centre 350 passed cards 1 and 2");
        assert_eq!(drop_row(&W, 8.0, 0, 500.0), 3, "past everything");
        // Dragging the last card left.
        assert_eq!(drop_row(&W, 8.0, 3, -40.0), 0);
        assert_eq!(drop_row(&W, 8.0, 3, 100.0), 1, "centre 150: right of card 0 only");
        assert_eq!(drop_row(&W, 8.0, 3, 200.0), 2, "centre 250: right of cards 0 and 1");
        assert_eq!(drop_row(&W, 8.0, 3, 280.0), 3, "centre 330: right of 0, 1, 2 -> unchanged");
        assert_eq!(drop_row(&[], 8.0, 0, 0.0), 0);
    }

    #[test]
    fn drop_marker_positions() {
        assert_eq!(drop_marker_x(&W, 8.0, 1, 1), None);
        // Moving card 3 to the front: marker in the gap before card 0.
        assert_eq!(drop_marker_x(&W, 8.0, 3, 0), Some(0.0));
        // Moving card 0 to the end: marker after card 3 (right edge 524 + half gap).
        assert_eq!(drop_marker_x(&W, 8.0, 0, 3), Some(528.0));
        // Moving card 0 to row 1: marker between card 1 and card 2 (208..216 -> 212).
        assert_eq!(drop_marker_x(&W, 8.0, 0, 1), Some(212.0));
        // Moving card 3 to row 1: marker between card 0 and card 1 (100..108 -> 104).
        assert_eq!(drop_marker_x(&W, 8.0, 3, 1), Some(104.0));
    }

    #[test]
    fn index_mappings_roundtrip() {
        for s in [WidgetSize::Small, WidgetSize::Medium, WidgetSize::Large] {
            assert_eq!(size_from_index(size_index(s)), s);
        }
        for c in WidgetCategory::ALL {
            assert_eq!(category_from_index(category_index(c)), Some(c));
        }
        assert_eq!(category_from_index(-1), None);
    }
}
