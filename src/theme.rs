//! Colors, fonts and small building blocks of the window.
//! The look comes from photographic slides: white mounts on a light table, and the red grease
//! pencil that marks the chosen ones.

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontFamily, FontId, Layout, Margin, Rect, RichText, Stroke,
    TextStyle, vec2,
};
use std::sync::Arc;

pub const TABLE: Color32 = Color32::from_rgb(0xDD, 0xE1, 0xE4);
pub const TABLE_SHADE: Color32 = Color32::from_rgb(0xC9, 0xCE, 0xD3);
pub const MOUNT: Color32 = Color32::from_rgb(0xFC, 0xFC, 0xFB);
pub const HOVER: Color32 = Color32::from_rgb(0xEE, 0xF0, 0xF2);
pub const PRESSED: Color32 = Color32::from_rgb(0xDF, 0xE3, 0xE6);
pub const LINE: Color32 = Color32::from_rgb(0xCD, 0xD2, 0xD6);
pub const INK: Color32 = Color32::from_rgb(0x1E, 0x23, 0x28);
pub const INK_SOFT: Color32 = Color32::from_rgb(0x59, 0x62, 0x6A);

pub const PENCIL: Color32 = Color32::from_rgb(0xC2, 0x33, 0x22);
pub const PENCIL_HOVER: Color32 = Color32::from_rgb(0xA8, 0x29, 0x1A);
pub const PENCIL_WASH: Color32 = Color32::from_rgb(0xFB, 0xE9, 0xE5);

pub const ALERT: Color32 = Color32::from_rgb(0x7A, 0x4B, 0x00);
pub const ALERT_FILL: Color32 = Color32::from_rgb(0xFF, 0xF0, 0xC9);

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(egui::Theme::Light);
    // Also makes the title bar of the window light.
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(egui::SystemTheme::Light));
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, regular(12.5)),
            (TextStyle::Body, regular(14.5)),
            (TextStyle::Button, regular(14.5)),
            (TextStyle::Heading, bold(20.0)),
            (TextStyle::Monospace, FontId::monospace(14.0)),
        ]
        .into();
        style.interaction.selectable_labels = false;
        style.interaction.tooltip_delay = 0.35;
        style.spacing.item_spacing = vec2(6.0, 8.0);
        style.spacing.button_padding = vec2(9.0, 5.0);
        style.spacing.interact_size.y = 30.0;
        style.spacing.menu_margin = Margin::same(6);
        style.spacing.slider_rail_height = 4.0;

        let v = &mut style.visuals;
        v.panel_fill = MOUNT;
        v.window_fill = MOUNT;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(8);
        v.extreme_bg_color = Color32::WHITE;
        v.override_text_color = None;
        v.weak_text_color = Some(INK_SOFT);
        v.selection.bg_fill = Color32::from_rgb(0xF3, 0xC4, 0xBC);
        v.selection.stroke = Stroke::new(1.0, INK);
        v.hyperlink_color = PENCIL;
        v.slider_trailing_fill = true;
        v.disabled_alpha = 0.4;

        let set = |w: &mut egui::style::WidgetVisuals, fill: Color32, edge: Color32| {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0, edge);
            w.fg_stroke = Stroke::new(1.5, INK);
            w.corner_radius = CornerRadius::same(5);
            w.expansion = 0.0;
        };
        set(&mut v.widgets.noninteractive, MOUNT, LINE);
        set(&mut v.widgets.inactive, MOUNT, LINE);
        set(&mut v.widgets.hovered, HOVER, INK_SOFT);
        set(&mut v.widgets.active, PRESSED, INK);
        set(&mut v.widgets.open, HOVER, INK_SOFT);
    });
}

/// Windows fonts: Segoe UI for Latin letters, Microsoft JhengHei for Chinese, Yu Gothic for
/// Japanese and Malgun Gothic for Korean, since file names and notes can contain them. Segoe UI
/// Symbol has the signs that are missing in all of these.
fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    let windows = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let folder = std::path::Path::new(&windows).join("Fonts");
    let mut load = |files: &[&str]| -> Vec<String> {
        let mut names = Vec::new();
        for file in files {
            if let Ok(bytes) = std::fs::read(folder.join(file)) {
                fonts.font_data.insert((*file).to_owned(), Arc::new(egui::FontData::from_owned(bytes)));
                names.push((*file).to_owned());
            }
        }
        names
    };
    let regular = load(&["segoeui.ttf", "msjh.ttc", "YuGothR.ttc", "malgun.ttf"]);
    let bold = load(&["seguisb.ttf", "msjhbd.ttc"]);
    let signs = load(&["seguisym.ttf"]);
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    // The icons come before the signs, as both use the same private numbers.
    let last: Vec<String> = ["phosphor".to_owned()].into_iter().chain(signs).chain(fallback).collect();
    for (family, names) in
        [(FontFamily::Proportional, regular), (FontFamily::Name("bold".into()), bold)]
    {
        let list = names.into_iter().chain(last.clone()).collect();
        fonts.families.insert(family, list);
    }
    fonts
}

/// The one button on screen that matters most.
pub fn primary_button(ui: &mut egui::Ui, text: impl Into<String>) -> egui::Response {
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        for (w, fill) in [
            (&mut widgets.inactive, PENCIL),
            (&mut widgets.hovered, PENCIL_HOVER),
            (&mut widgets.active, PENCIL_HOVER),
        ] {
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0, fill);
            w.fg_stroke = Stroke::new(1.5, Color32::WHITE);
        }
        let text = RichText::new(text).font(bold(14.5));
        ui.add(egui::Button::new(text).min_size(vec2(0.0, 32.0)))
    })
    .inner
}

/// A button that stays marked while it is on.
pub fn toggle(ui: &mut egui::Ui, is_on: bool, text: impl Into<egui::WidgetText>) -> egui::Response {
    ui.scope(|ui| {
        if is_on {
            let widgets = &mut ui.visuals_mut().widgets;
            for w in [&mut widgets.inactive, &mut widgets.hovered] {
                w.weak_bg_fill = PENCIL_WASH;
                w.bg_stroke = Stroke::new(1.0, PENCIL);
                w.fg_stroke = Stroke::new(1.5, PENCIL_HOVER);
            }
        }
        ui.add(egui::Button::new(text).min_size(vec2(30.0, 30.0)))
    })
    .inner
}

/// Gives an icon button a name for screen readers, and a tooltip.
pub fn named(response: egui::Response, name: &str) -> egui::Response {
    named_with(response, name, name)
}

pub fn named_with(response: egui::Response, name: &str, hint: &str) -> egui::Response {
    let enabled = response.enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
    response.on_hover_text(hint)
}

/// The white frame around a slide, with a thin shadow below it.
pub fn paint_mount(painter: &egui::Painter, rect: Rect, radius: u8) {
    painter.rect_filled(rect.translate(vec2(0.0, 1.5)), radius, TABLE_SHADE);
    painter.rect_filled(rect, radius, MOUNT);
}

/// A bar with the percentage below it, and room for more behind that.
pub fn progress_bar(ui: &mut egui::Ui, progress: f32, more: impl FnOnce(&mut egui::Ui)) {
    ui.add(egui::ProgressBar::new(progress).desired_height(12.0).corner_radius(6).fill(PENCIL));
    ui.horizontal(|ui| {
        let percent = format!("{:.0}%", progress * 100.0);
        ui.label(RichText::new(percent).font(bold(14.5)).color(INK));
        more(ui);
    });
}

/// A row of dialog buttons, the main one at the right.
pub fn buttons(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let size = vec2(ui.available_width(), 34.0);
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), add);
}
