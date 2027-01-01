use crate::{
    app::{Editor, TimelineDrag},
    media::*,
};
use egui::{Color32 as C, *};
use std::time::Duration;

pub fn run() {
    let mut viewport = ViewportBuilder::default()
        .with_app_id("vidcord")
        .with_title("vidcord")
        .with_inner_size([463., 696.])
        .with_resizable(false)
        .with_maximize_button(false);
    viewport = viewport.with_icon(IconData {
        width: 64,
        height: 64,
        rgba: include_bytes!(concat!(env!("OUT_DIR"), "/icon.rgba")).to_vec(),
    });
    #[cfg(feature = "glow")]
    eframe::run_native(
        "vidcord",
        eframe::NativeOptions {
            viewport,
            renderer: eframe::Renderer::Glow,
            persist_window: false,
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(Editor::new(cc.egui_ctx.clone())))),
    )
    .expect("create OpenGL window");
    #[cfg(not(feature = "glow"))]
    crate::window::run(viewport);
}
#[cfg(feature = "glow")]
impl eframe::App for Editor {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.draw(ui)
    }
}
// Helvetica Neue is a collection. Its first face is not necessarily regular.
#[cfg(target_os = "macos")]
fn mac_face(bold: bool) -> Option<FontData> {
    use skrifa::{raw::FileRef, string::StringId, MetadataProvider};
    let name = if bold {
        "HelveticaNeue-Medium"
    } else {
        "HelveticaNeue"
    };
    // Regular and medium are indices in the same 4 MB collection. Share the
    // backing bytes for the lifetime of the editor, including DPI changes.
    static COLLECTION: std::sync::OnceLock<Option<Vec<u8>>> = std::sync::OnceLock::new();
    if let Some(bytes) =
        COLLECTION.get_or_init(|| std::fs::read("/System/Library/Fonts/HelveticaNeue.ttc").ok())
    {
        if let Ok(file) = FileRef::new(bytes) {
            for (index, face) in file.fonts().enumerate() {
                let Ok(face) = face else { continue };
                if face
                    .localized_strings(StringId::POSTSCRIPT_NAME)
                    .any(|n| n.chars().eq(name.chars()))
                {
                    let mut data = FontData::from_static(bytes);
                    data.index = index as u32;
                    return Some(data);
                }
            }
        }
    }
    let fallback = if bold { "Arial Bold.ttf" } else { "Arial.ttf" };
    std::fs::read(format!("/System/Library/Fonts/Supplemental/{fallback}"))
        .ok()
        .map(FontData::from_owned)
}
#[cfg(all(test, target_os = "macos"))]
#[test]
fn mac_editor_has_distinct_system_weights() {
    let weight = |bold| {
        let data = mac_face(bold).expect("missing macOS system font");
        use skrifa::MetadataProvider;
        let face = skrifa::FontRef::from_index(&data.font, data.index).unwrap();
        assert!(face.charmap().map('A').is_some());
        face.attributes().weight
    };
    assert!(weight(true) > weight(false));
}
pub fn setup(ctx: &Context, fonts: FontDefinitions) {
    #[cfg(all(feature = "e2e", target_os = "macos"))]
    match std::env::var("VIDCORD_CAPTURE_THEME").as_deref() {
        Ok("dark") => ctx.set_theme(egui::Theme::Dark),
        Ok("light") => ctx.set_theme(egui::Theme::Light),
        _ => {}
    }
    ctx.set_zoom_factor(0.8);
    ctx.all_styles_mut(|style| {
        style
            .text_styles
            .insert(TextStyle::Body, FontId::proportional(15.));
        style
            .text_styles
            .insert(TextStyle::Button, FontId::proportional(15.));
        style.spacing.interact_size.y = 33.;
        style.spacing.button_padding = vec2(11., 6.);
        style.spacing.menu_margin = Margin::same(7);
        style.spacing.window_margin = Margin::same(18);
        style.visuals.window_corner_radius = 14.into();
        style.visuals.menu_corner_radius = 10.into();
        let dark = style.visuals.dark_mode;
        style.visuals.window_fill = rgb(if dark { 0x23252a } else { 0xf6f6f8 });
        style.visuals.window_stroke =
            Stroke::new(1.0_f32, rgb(if dark { 0x42454d } else { 0xdadadf }));
        style.visuals.override_text_color = Some(rgb(if dark { 0xe8e8eb } else { 0x1f1f21 }));
        style.visuals.selection.bg_fill = rgb(if dark { 0x30475f } else { 0xcfe4ff });
        for w in [
            &mut style.visuals.widgets.inactive,
            &mut style.visuals.widgets.hovered,
            &mut style.visuals.widgets.active,
        ] {
            w.corner_radius = 7.into();
        }
        style.visuals.window_shadow = epaint::Shadow::NONE;
        style.visuals.popup_shadow = epaint::Shadow::NONE;
    });
    ctx.set_fonts(fonts);
}

pub fn load_fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let bold = FontFamily::Name("semibold".into());
    fonts.families.insert(
        bold.clone(),
        fonts.families[&FontFamily::Proportional].clone(),
    );
    for (family, name, paths) in [
        (
            FontFamily::Proportional,
            "system",
            [
                "C:/Windows/Fonts/segoeui.ttf",
                "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
                "/usr/share/fonts/noto/NotoSans-Regular.ttf",
                "/usr/share/fonts/google-noto-sans-fonts/NotoSans-Regular.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            ],
        ),
        (
            bold,
            "bold",
            [
                "C:/Windows/Fonts/seguisb.ttf",
                "/usr/share/fonts/truetype/noto/NotoSans-Medium.ttf",
                "/usr/share/fonts/noto/NotoSans-Medium.ttf",
                "/usr/share/fonts/google-noto-sans-fonts/NotoSans-Medium.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            ],
        ),
    ] {
        #[cfg(target_os = "macos")]
        let font = {
            let _ = paths;
            mac_face(name == "bold")
        };
        #[cfg(not(target_os = "macos"))]
        let font = paths
            .iter()
            .find_map(|p| std::fs::read(p).ok())
            .map(FontData::from_owned);
        if let Some(mut data) = font {
            // Segoe UI's line box centers below the visible capital letters.
            // Correct its baseline in em units for labels and editable fields.
            if cfg!(windows) {
                data.tweak.y_offset_factor = -0.11;
            }
            fonts.font_data.insert(name.into(), data.into());
            fonts
                .families
                .get_mut(&family)
                .unwrap()
                .insert(0, name.into());
        }
    }
    fonts
}
// The base design is 578 points wide. The zoom transform scales the whole
// client, so hit testing, video and controls all share the same coordinates.
const GUTTER: f32 = 18.;
const CONTENT: f32 = 578. - 2. * GUTTER;
const GAP: f32 = 8.;
const FIELD_HEIGHT: f32 = 40.;
const INSET: f32 = 10.;
fn full_row(y: f32, h: f32) -> Rect {
    r(GUTTER, y, CONTENT, h)
}
fn fields<const N: usize>(y: f32, widths: [f32; N]) -> [Rect; N] {
    let mut x = GUTTER;
    let rects = widths.map(|width| {
        let cell = r(x, y, width, FIELD_HEIGHT);
        x += width + GAP;
        cell
    });
    debug_assert_eq!(x - GAP, GUTTER + CONTENT);
    rects
}
fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
fn rgb(n: u32) -> C {
    C::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}
fn dark(ui: &Ui) -> bool {
    ui.visuals().dark_mode
}
fn bg(ui: &Ui) -> C {
    rgb(if dark(ui) { 0x15161a } else { 0xececf0 })
}
fn surface(ui: &Ui) -> C {
    rgb(if dark(ui) { 0x23252a } else { 0xf6f6f8 })
}
fn raised(ui: &Ui) -> C {
    rgb(if dark(ui) { 0x38383d } else { 0xffffff })
}
fn stroke(ui: &Ui) -> C {
    rgb(if dark(ui) { 0x42454d } else { 0xdadadf })
}
fn fg(ui: &Ui) -> C {
    rgb(if dark(ui) { 0xe8e8eb } else { 0x1f1f21 })
}
fn dim(ui: &Ui) -> C {
    rgb(if dark(ui) { 0xb7bbc4 } else { 0x51555e })
}
fn blue(ui: &Ui) -> C {
    rgb(if dark(ui) { 0x85c6ff } else { 0x0054ad })
}
fn panel(ui: &Ui, rect: Rect, rad: u8, fill: C, border: C) {
    let p = ui.painter();
    p.rect(
        rect,
        rad,
        fill,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
}
fn card(ui: &Ui, rect: Rect) {
    panel(ui, rect, 10, surface(ui), stroke(ui))
}
fn label(ui: &Ui, rect: Rect, text: &str, size: f32, color: C, center: bool, bold: bool) {
    let font = if bold {
        FontId::new(size, FontFamily::Name("semibold".into()))
    } else {
        FontId::proportional(size)
    };
    let mut job = text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = text::TextWrapping::truncate_at_width(rect.width());
    let g = ui.painter().layout_job(job);
    let x = if center {
        rect.center().x - g.size().x / 2.
    } else {
        rect.left()
    };
    ui.painter()
        .with_clip_rect(rect)
        .galley(pos2(x, rect.center().y - g.size().y / 2.), g, color);
}
fn icon(ui: &Ui, rect: Rect, s: &str, color: C) -> bool {
    let paint = ui.painter();
    let pt = rect.center();
    let pen = Stroke::new(1.65_f32, color);
    let line = |points: &[(f32, f32)]| {
        paint.add(Shape::line(
            points.iter().map(|(x, y)| pt + vec2(*x, *y)).collect(),
            pen,
        ));
    };
    match s {
        "Close dialog" => {
            line(&[(-5., -5.), (5., 5.)]);
            line(&[(-5., 5.), (5., -5.)]);
        }
        "−" => line(&[(-6., 0.), (6., 0.)]),
        "+" => {
            line(&[(-6., 0.), (6., 0.)]);
            line(&[(0., -6.), (0., 6.)]);
        }
        "↑" | "↓" => {
            let tip = if s == "↑" { -6. } else { 6. };
            line(&[(0., -tip), (0., tip)]);
            line(&[(-5., 0.), (0., tip), (5., 0.)]);
        }
        "Camera" => {
            line(&[
                (-9., -5.),
                (-4., -5.),
                (-2., -8.),
                (2., -8.),
                (4., -5.),
                (9., -5.),
                (9., 7.),
                (-9., 7.),
                (-9., -5.),
            ]);
            paint.circle_stroke(pt + vec2(0., 1.), 3.5, pen);
        }
        "◁" | "◁  Keep audio" => {
            let x = if s == "◁" { 0. } else { -42. };
            line(&[
                (x - 7., -2.),
                (x - 4., -2.),
                (x, -5.),
                (x, 5.),
                (x - 4., 2.),
                (x - 7., 2.),
                (x - 7., -2.),
            ]);
            line(&[(x + 3., -3.), (x + 5., 0.), (x + 3., 3.)]);
            if x != 0. {
                label(
                    ui,
                    rect.translate(vec2(12., 0.)),
                    "Keep audio",
                    14.,
                    color,
                    true,
                    true,
                )
            }
        }
        "≋" => {
            for i in -2i32..=2 {
                let x = i as f32 * 3.;
                let h = 6. - i.abs() as f32 * 1.8;
                line(&[(x, -h), (x, h)])
            }
        }
        "☷" => {
            for (i, x) in [-3., 4., 0.].iter().enumerate() {
                let y = i as f32 * 5. - 5.;
                line(&[(-8., y), (8., y)]);
                paint.circle_filled(pt + vec2(*x, y), 2.3, color);
            }
        }
        "↶" | "↷" => {
            let d = if s == "↶" { 1. } else { -1. };
            let arc = (0..22)
                .map(|i| {
                    let t = -2.65 + i as f32 * 0.24;
                    (7. * d * t.cos(), 7. * t.sin())
                })
                .collect::<Vec<_>>();
            line(&arc);
            line(&[(-7. * d, -8.), (-7. * d, -2.), (-d, -2.)]);
        }
        "⇄" => {
            line(&[(-7., 1.), (-7., -3.), (-5., -5.), (6., -5.), (3., -8.)]);
            line(&[(6., -5.), (3., -2.)]);
            line(&[(7., -1.), (7., 3.), (5., 5.), (-6., 5.), (-3., 8.)]);
            line(&[(-6., 5.), (-3., 2.)]);
        }
        "│‹ In" | "›│Out" => {
            let x = if s == "│‹ In" { -13. } else { -10. };
            let d = if s == "│‹ In" { 1. } else { -1. };
            line(&[(x, -6.), (x, 6.)]);
            line(&[(x + 8. * d, -4.), (x + 3. * d, 0.), (x + 8. * d, 4.)]);
            label(
                ui,
                rect.translate(vec2(8., 0.)),
                if d > 0. { "In" } else { "Out" },
                14.,
                color,
                true,
                false,
            )
        }
        "◉" => {
            paint.circle_filled(pt, 8., color);
            paint.circle_filled(pt, 5., bg(ui));
            line(&[(-5., -5.), (-5., -8.), (-2., -6.)]);
            line(&[(5., -5.), (5., -8.), (2., -6.)]);
            paint.rect_filled(
                Rect::from_center_size(pt + vec2(0., 6.), vec2(5., 7.)),
                1,
                bg(ui),
            );
        }
        "◎" => {
            paint.circle_stroke(pt, 8., pen);
            line(&[(-8., 0.), (8., 0.)]);
            line(&[
                (0., -8.),
                (-3., -4.),
                (-3., 4.),
                (0., 8.),
                (3., 4.),
                (3., -4.),
                (0., -8.),
            ]);
        }
        "✉" => {
            paint.rect_stroke(
                Rect::from_center_size(pt, vec2(16., 12.)),
                1,
                pen,
                StrokeKind::Inside,
            );
            line(&[(-8., -5.), (0., 1.), (8., -5.)]);
        }
        "▷" | "Ⅱ" => {
            if s == "Ⅱ" {
                for x in [-4., 4.] {
                    line(&[(x, -8.), (x, 8.)])
                }
            } else {
                paint.rect_stroke(
                    Rect::from_center_size(pt, vec2(24., 22.)),
                    3,
                    pen,
                    StrokeKind::Inside,
                );
                line(&[(-3., -5.), (5., 0.), (-3., 5.), (-3., -5.)]);
            }
        }
        _ => return false,
    }
    true
}
fn center(ui: &Ui, rect: Rect, text: &str, size: f32, color: C) {
    if !icon(ui, rect, text, color) {
        label(ui, rect, text, size, color, true, true)
    }
}
fn focus_outline(ui: &Ui, b: &Response) {
    if b.has_focus() {
        ui.painter().rect_stroke(
            b.rect.expand(1.),
            7,
            Stroke::new(2.0_f32, blue(ui)),
            StrokeKind::Outside,
        );
    }
}
fn named(b: Response, label: &str) -> Response {
    b.ctx
        .accesskit_node_builder(b.id, |node| node.set_label(label.to_owned()));
    b
}
fn option_switch(ui: &mut Ui, name: &str, enabled: &mut bool) {
    let row = control_row(ui, 30.);
    let response = hit(ui, row, name);
    if response.clicked() {
        *enabled = !*enabled;
    }
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *enabled, name)
    });
    label(
        ui,
        Rect::from_min_max(row.min, row.max - vec2(50., 0.)),
        name,
        14.,
        if response.hovered() { blue(ui) } else { fg(ui) },
        false,
        false,
    );
    let track = Rect::from_center_size(row.right_center() - vec2(19., 0.), vec2(38., 22.));
    let color = if *enabled { rgb(0x1669cb) } else { stroke(ui) };
    ui.painter().rect_filled(track, 11, color);
    ui.painter().circle_filled(
        track.center() + vec2(if *enabled { 8. } else { -8. }, 0.),
        8.,
        C::WHITE,
    );
}
// A modifier may already have been released by the time the frame is drawn.
fn shortcut_pressed(ui: &Ui, key: Key, shortcut: Modifiers) -> bool {
    ui.input(|input| {
        input.events.iter().any(|event| {
            matches!(event, Event::Key { key: pressed, pressed: true, modifiers, .. }
                if *pressed == key && modifiers.matches_exact(shortcut))
        })
    })
}
fn timeline_focused(ui: &Ui) -> bool {
    ui.memory(|m| {
        m.has_focus(Id::new("track"))
            || [false, true]
                .iter()
                .any(|end| m.has_focus(Id::new(("trim", *end))))
    })
}

fn control_row(ui: &mut Ui, height: f32) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover())
        .0
}
fn hit(ui: &mut Ui, rect: Rect, name: &str) -> Response {
    let b = ui
        .interact(
            rect,
            if name == "Close dialog" {
                Id::new("dialog close")
            } else {
                ui.id().with((rect.left() as i32, rect.top() as i32))
            },
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    b.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), name));
    focus_outline(ui, &b);
    b
}
fn button(ui: &mut Ui, rect: Rect, text: &str, active: bool) -> Response {
    let name = match text {
        "☷" => "Audio mixer",
        "ℹ" => "Available encoders",
        "◁" => "Remove audio",
        "×" if rect.width() > 32. => "Restore audio",
        "≋" => "Normalize audio",
        "│‹ In" => "Set trim start",
        "›│Out" => "Set trim end",
        "↶" => "Undo trim",
        "↷" => "Redo trim",
        "⇄" => "Loop playback",
        "···" => "Timeline options",
        "Camera" => "Save frame as PNG",
        "↑" => "Move video up",
        "↓" => "Move video down",
        "×" => "Remove video",
        _ => text,
    };
    let b = hit(ui, rect, name);
    if matches!(text, "⇄" | "≋" | "◁") || text == "×" && rect.width() > 32. {
        b.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), active, name));
    }
    panel(
        ui,
        rect,
        8,
        if active {
            rgb(if dark(ui) { 0x324254 } else { 0xddebff })
        } else if b.hovered() {
            raised(ui)
        } else {
            surface(ui)
        },
        if b.has_focus() {
            blue(ui)
        } else if active {
            rgb(0x4788c9)
        } else {
            stroke(ui)
        },
    );
    center(
        ui,
        rect,
        text,
        if text.chars().count() < 3 { 18. } else { 14. },
        if active { blue(ui) } else { dim(ui) },
    );
    b
}
fn is_hevc(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains("hevc") || name.contains("265")
}

fn encoder_warning(ui: &mut Ui, field: Rect, encoder: &str) {
    if !is_hevc(encoder) {
        return;
    }
    let warning = "H.265 can improve quality at the same file size. Some devices, browsers and older Discord clients may show a black screen or play audio only. Choose H.264 for wider compatibility.";
    let rect = r(field.right() - 24., field.top() - 24., 24., 22.);
    let response = hit(ui, rect, warning);
    if response.has_focus() || response.clicked() {
        response.show_tooltip_text(warning);
    } else {
        response.on_hover_text(warning);
    }
    ui.painter().circle_filled(rect.center(), 9., rgb(0xffbf47));
    center(ui, rect, "!", 15., C::BLACK);
}

fn draft_email(subject: &str, body: &str) -> url::Url {
    let mut url = url::Url::parse("mailto:owner@vidcord.app").unwrap();
    url.query_pairs_mut()
        .append_pair("subject", subject)
        .append_pair("body", body);
    // Mail clients expect percent-encoded spaces instead of form-style plus signs.
    let query = url.query().unwrap().replace('+', "%20");
    url.set_query(Some(&query));
    url
}

fn combo(ui: &mut Ui, rect: Rect, title: &str, choices: &[&str], value: &mut usize) -> bool {
    filtered_combo(ui, rect, title, choices, value, |_| true)
}
fn filtered_combo(
    ui: &mut Ui,
    rect: Rect,
    title: &str,
    choices: &[&str],
    value: &mut usize,
    visible: impl Fn(usize) -> bool,
) -> bool {
    if !title.is_empty() {
        label(
            ui,
            r(rect.left(), rect.top() - 24., rect.width(), 22.),
            title,
            15.,
            dim(ui),
            false,
            false,
        )
    }
    let shown = if visible(*value) { *value } else { 0 };
    let choice = choices.get(shown).copied().unwrap_or("");
    let title = if title.is_empty() {
        "Settings preset"
    } else {
        title
    };
    let b = hit(ui, rect, title).on_hover_text(choice);
    b.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, ui.is_enabled(), title));
    b.ctx
        .accesskit_node_builder(b.id, |node| node.set_value(choice.to_owned()));
    panel(
        ui,
        rect,
        8,
        surface(ui),
        if b.hovered() { blue(ui) } else { stroke(ui) },
    );
    label(
        ui,
        Rect::from_min_max(rect.min + vec2(INSET, 0.), rect.max - vec2(23., 0.)),
        choice,
        14.,
        fg(ui),
        false,
        false,
    );
    let p = rect.right_center() - vec2(12., 1.);
    ui.painter().add(Shape::line(
        vec![p - vec2(5., 2.), p + vec2(0., 3.), p + vec2(5., -2.)],
        Stroke::new(1.60_f32, dim(ui)),
    ));
    let mut changed = false;
    let width = choices
        .iter()
        .map(|t| {
            ui.painter()
                .layout_no_wrap((*t).into(), FontId::proportional(15.), fg(ui))
                .size()
                .x
                + 42.
        })
        .fold(rect.width().max(158.), f32::max)
        .min(400.);
    Popup::menu(&b).width(width).show(|ui| {
        ui.spacing_mut().item_spacing.y = 3.;
        ScrollArea::vertical().max_height(320.).show(ui, |ui| {
            for (idx, s) in choices.iter().enumerate().filter(|(i, _)| visible(*i)) {
                if ui
                    .add_sized(
                        [width - 18., 35.],
                        Button::selectable(idx == shown, *s).truncate(),
                    )
                    .clicked()
                {
                    *value = idx;
                    changed = true;
                    ui.close();
                }
            }
        });
    });
    changed
}
fn input(ui: &mut Ui, rect: Rect, title: &str, value: &mut String, hint: &str) -> Response {
    label(
        ui,
        r(rect.left(), rect.top() - 24., rect.width(), 22.),
        title,
        15.,
        dim(ui),
        false,
        false,
    );
    panel(ui, rect, 8, surface(ui), stroke(ui));
    let response = named(
        ui.put(
            rect.shrink2(vec2(INSET - 3., 4.)),
            TextEdit::singleline(value)
                .id(ui.make_persistent_id(title))
                .frame(Frame::NONE)
                .vertical_align(Align::Center)
                .text_color(fg(ui))
                .font(FontId::proportional(14.))
                .hint_text(RichText::new(hint).color(dim(ui))),
        ),
        title,
    );
    if response.gained_focus() {
        let mut state = TextEdit::load_state(ui.ctx(), response.id).unwrap_or_default();
        state.cursor.set_char_range(Some(text::CCursorRange::two(
            text::CCursor::default(),
            text::CCursor::new(value.chars().count()),
        )));
        state.store(ui.ctx(), response.id);
    }
    response
}
fn encoder_input(
    ui: &mut Ui,
    rect: Rect,
    value: &mut String,
    encoders: &[(String, String)],
    listed: &[(String, String)],
) {
    let id = ui.make_persistent_id("advanced encoder suggestions");
    let open = Popup::is_id_open(ui.ctx(), id);
    let (mut index, mut filtering) = ui
        .data(|data| data.get_temp::<(usize, bool)>(id))
        .unwrap_or_default();
    let field_id = ui.make_persistent_id("Encoder");
    let caret_at_end = |ui: &Ui, value: &str| {
        TextEdit::load_state(ui.ctx(), field_id)
            .and_then(|state| state.cursor.char_range())
            .and_then(|range| range.single())
            .is_some_and(|caret| caret.index == value.chars().count())
    };
    let previous = index;
    let mut accept = false;
    if open && ui.memory(|m| m.has_focus(field_id)) {
        let at_end = caret_at_end(ui, value);
        if let Some(prediction) = ui.data(|data| data.get_temp::<String>(id)) {
            let complete = ui.input_mut(|i| {
                i.consume_key(Modifiers::NONE, Key::Tab)
                    || (at_end && i.consume_key(Modifiers::NONE, Key::ArrowRight))
            });
            if complete {
                *value = prediction;
                let mut state = TextEdit::load_state(ui.ctx(), field_id).unwrap_or_default();
                state
                    .cursor
                    .set_char_range(Some(text::CCursorRange::one(text::CCursor::new(
                        value.len(),
                    ))));
                state.store(ui.ctx(), field_id);
                Popup::close_id(ui.ctx(), id);
                input(ui, rect, "Encoder", value, "libx264");
                return;
            }
        }
        ui.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                index += 1;
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                index = index.saturating_sub(1);
            }
            accept = i.consume_key(Modifiers::NONE, Key::Enter);
        });
    }
    let field = input(ui, rect, "Encoder", value, "libx264");
    if field.gained_focus() || field.clicked() || field.changed() {
        Popup::open_id(ui.ctx(), id);
        filtering = field.changed();
        index = 0;
    } else if !open {
        return;
    }
    // Browse on focus, then narrow the list as the user types.
    let query = if filtering {
        value.trim().to_ascii_lowercase()
    } else {
        String::new()
    };
    let mut matches: Vec<_> = encoders
        .iter()
        .filter(|(name, _)| name.contains(&query))
        .collect();
    if !query.is_empty() {
        matches.extend(listed.iter().filter(|(name, _)| {
            name.contains(&query)
                && crate::compression::valid_encoder_name(name)
                && !encoders.iter().any(|(known, _)| known == name)
        }));
    }
    matches.sort_by_key(|(name, _)| {
        if filtering {
            !name.starts_with(&query)
        } else {
            name != value
        }
    });
    if matches.is_empty() {
        Popup::close_id(ui.ctx(), id);
        return;
    }
    index = index.min(matches.len() - 1);
    ui.data_mut(|data| {
        data.insert_temp(id, (index, filtering));
        data.remove::<String>(id);
    });
    let suggestion = &matches[0].0;
    if !query.is_empty()
        && suggestion.starts_with(&query)
        && suggestion.len() > query.len()
        && value.len() == query.len()
        && field.has_focus()
    {
        ui.data_mut(|data| data.insert_temp(id, suggestion.clone()));
        if caret_at_end(ui, value) {
            let font = FontId::proportional(14.);
            let width = ui
                .painter()
                .layout_no_wrap(value.clone(), font.clone(), fg(ui))
                .size()
                .x;
            ui.painter().with_clip_rect(field.rect).text(
                field.rect.left_center() + vec2(width, 0.),
                Align2::LEFT_CENTER,
                &suggestion[query.len()..],
                font,
                dim(ui),
            );
        }
    }
    Popup::menu(&field)
        .id(id)
        .open_memory(None)
        .anchor(rect)
        .close_behavior(if field.clicked() {
            PopupCloseBehavior::IgnoreClicks
        } else {
            PopupCloseBehavior::CloseOnClickOutside
        })
        .width(210.)
        .show(|ui| {
            ScrollArea::vertical().max_height(235.).show(ui, |ui| {
                for (i, (name, description)) in matches.iter().enumerate() {
                    let label = if encoders.iter().any(|(known, _)| known == name) {
                        name.clone()
                    } else {
                        format!("{name} (FFmpeg)")
                    };
                    let row = ui
                        .add_sized(
                            [190., 30.],
                            Button::selectable(i == index, label).truncate(),
                        )
                        .on_hover_text(description);
                    if i == index && (index != previous || field.changed() || field.clicked()) {
                        row.scroll_to_me(None);
                    }
                    if row.clicked() || (accept && i == index) {
                        value.clone_from(name);
                        field.surrender_focus();
                        ui.close();
                    }
                }
            });
        });
}
pub(crate) fn timeline_label(t: f64, clock: bool) -> String {
    if !clock {
        return format!("{t:.1}s");
    }
    let n = (t * 10.).round() as u64;
    format!(
        "{}:{:02}:{:02}.{}",
        n / 36000,
        n / 600 % 60,
        n / 10 % 60,
        n % 10
    )
}
pub(crate) fn timeline_seconds(input: &str) -> Option<f64> {
    let parse = |s: &str| {
        s.trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.)
    };
    let mut parts = input.trim().trim_end_matches(['s', 'S']).split(':').rev();
    let sec = parse(parts.next()?)?;
    let Some(min) = parts.next() else {
        return Some(sec);
    };
    let min = parse(min)?;
    if sec >= 60. || min.fract() != 0. {
        return None;
    }
    let hr = match parts.next() {
        Some(hr) if min < 60. => parse(hr)?,
        Some(_) => return None,
        None => 0.,
    };
    let result = hr * 3600. + min * 60. + sec;
    (parts.next().is_none() && hr.fract() == 0. && result.is_finite()).then_some(result)
}
pub(crate) fn encoder_row(line: &str) -> Option<(&str, &str)> {
    let (flags, rest) = line.trim().split_once(char::is_whitespace)?;
    if flags.len() != 6 || !flags.starts_with('V') {
        return None;
    }
    let (name, desc) = rest.trim().split_once(char::is_whitespace)?;
    if name == "=" {
        return None;
    }
    Some((name, desc.trim()))
}
pub(crate) fn batch_counts(clips: &[Clip]) -> String {
    let (mut complete, mut failed, mut cancelled) = (0, 0, 0);
    for clip in clips {
        match clip.phase.as_str() {
            "completed" => complete += 1,
            "failed" => failed += 1,
            "cancelled" => cancelled += 1,
            _ => {}
        }
    }
    format!("{complete} complete · {failed} failed · {cancelled} cancelled")
}
fn metadata(c: &Clip) -> String {
    let (w, h) = c.dimensions();
    let codec = c.data["codec"]
        .as_str()
        .unwrap_or("")
        .to_uppercase()
        .replace("H264", "H.264");
    format!(
        "{w}×{h} · {:.2} fps · {codec} · {:.2} Mbps · {}:{:04.1}",
        c.fps(),
        c.data["bitrate"].as_f64().unwrap_or_default() / 1000.,
        c.duration as u64 / 60,
        c.duration % 60.
    )
    .replace(".00 fps", " fps")
}
impl Editor {
    pub fn draw(&mut self, ui: &mut Ui) {
        self.tick();
        let audible = self.audible_track();
        let ctx = ui.ctx().clone();
        if !self.busy && self.panel.is_empty() {
            #[cfg(feature = "glow")]
            if !ctx.egui_wants_keyboard_input()
                && ctx.input(|i| i.modifiers.command && i.key_pressed(Key::V))
            {
                self.paste()
            }
            let dropped = ctx.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .filter_map(|f| f.path.clone())
                    .collect::<Vec<_>>()
            });
            if !dropped.is_empty() {
                self.load(dropped, false)
            }
        }
        let batch = self.mode == 4;
        let monitor = ctx
            .input(|i| i.viewport().monitor_size)
            .map(|m| m * ctx.zoom_factor())
            .unwrap_or(vec2(1920., 1080.));
        let (height, scale) = fit_window(monitor, batch);
        if (ctx.zoom_factor() - scale).abs() > 0.001 {
            ctx.set_zoom_factor(scale)
        }
        let size = vec2(578., height);
        let bounds = ctx.content_rect();
        if (bounds.width() - size.x).abs() > 1.6 || (bounds.height() - height).abs() > 1.6 {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        }
        ui.painter().rect_filled(bounds, 0, bg(ui));
        // Native drag fields use the same border and radius as the menus.
        let fill = surface(ui);
        let edge = stroke(ui);
        let widgets = &mut ui.visuals_mut().widgets;
        widgets.inactive.weak_bg_fill = fill;
        widgets.inactive.bg_stroke = Stroke::new(1.0_f32, edge);
        widgets.inactive.corner_radius = 8.into();
        widgets.hovered.corner_radius = 8.into();
        widgets.active.corner_radius = 8.into();
        let offset = height - 869.;
        ui.scope(|ui| {
            if self.busy || !self.panel.is_empty() {
                ui.disable()
            }
            self.header(ui);
            self.controls(ui);
            if batch {
                self.queue(ui, offset)
            } else {
                // Resolve timeline input before painting a cached video frame.
                self.timeline(ui, offset);
                self.player(ui, offset)
            }
            self.output(ui, offset);
        });
        self.action(ui, offset);
        self.dialog(ui);
        self.autosave();
        if self.preview.playing && audible != self.audible_track() {
            self.seek(self.preview.at, true)
        }
        self.show_notices(&ctx);
    }
    fn show_notices(&mut self, ctx: &Context) {
        let lifetime = Duration::from_secs(5);
        self.notices.retain(|(_, start)| start.elapsed() < lifetime);
        let mut top = 15.;
        let mut dismiss = None;
        for (index, (message, start)) in self.notices.iter().enumerate().rev() {
            ctx.request_repaint_after(lifetime.saturating_sub(start.elapsed()));
            let id = Id::new(("notice", start));
            let area = Area::new(id)
                .default_size(vec2(366., 48.))
                .order(Order::Foreground)
                .movable(false)
                .anchor(Align2::RIGHT_TOP, vec2(-16., top))
                .show(ctx, |ui| {
                    Frame::new()
                        .fill(surface(ui))
                        .stroke((1., stroke(ui)))
                        .inner_margin(10)
                        .corner_radius(10)
                        .show(ui, |ui| {
                            ui.horizontal_top(|ui| {
                                ui.set_width(344.);
                                let text = ui.add_sized([300., 24.], Label::new(message).wrap());
                                ctx.accesskit_node_builder(text.id, |node| {
                                    node.set_live(accesskit::Live::Polite)
                                });
                                let close = ui.add_sized([26., 26.], Button::new("×").frame(false));
                                if named(close, "Dismiss notification").clicked() {
                                    dismiss = Some(index);
                                }
                            });
                        });
                });
            top += area.response.rect.height() + 8.;
        }
        if let Some(index) = dismiss {
            self.notices.remove(index);
        }
    }
    fn header(&mut self, ui: &mut Ui) {
        let area = r(GUTTER, 9., CONTENT - GAP - 96., 96.);
        card(ui, area);
        let folder = r(464., 9., 96., 96.);
        card(ui, folder);
        let p = ui.painter();
        p.rect_stroke(
            r(503., 42., 20., 11.),
            2,
            Stroke::new(1.50_f32, dim(ui)),
            StrokeKind::Inside,
        );
        p.line_segment(
            [pos2(504., 40.), pos2(511., 40.)],
            Stroke::new(2.0_f32, dim(ui)),
        );
        center(ui, r(466., 60., 95., 27.), "Add Folder", 14., dim(ui));
        if hit(ui, folder, "Add folder").clicked() {
            if let Some(paths) = rfd::FileDialog::new().pick_folders() {
                self.load(paths, false)
            }
        }
        let browse = if self.importing {
            center(ui, area, &self.scan_progress, 16., fg(ui));
            false
        } else if let Some(c) = self.clips.get(self.index) {
            let many = self.mode == 4;
            ui.painter().rect_filled(
                r(31., 39., 38., 37.),
                10,
                rgb(if dark(ui) { 0x334354 } else { 0xddebff }),
            );
            ui.painter().rect_stroke(
                r(40., 49., 19., 17.),
                3,
                Stroke::new(1.5_f32, blue(ui)),
                StrokeKind::Inside,
            );
            center(ui, r(32., 39., 36., 37.), "▶", 10., blue(ui));
            let title = if many {
                format!("{} videos selected", self.clips.len())
            } else {
                c.name().to_string()
            };
            label(ui, r(81., 34., 296., 26.), &title, 16., fg(ui), false, true);
            let info = if many {
                "Batch mode · trims and encodes each video".into()
            } else {
                metadata(c)
            };
            label(
                ui,
                r(81., 59., 298., 22.),
                &info,
                13.,
                dim(ui),
                false,
                false,
            );
            center(ui, r(377., 34., 71., 49.), "Change…", 14., blue(ui));
            hit(ui, area, &format!("Change video, {title}, {info}")).clicked()
        } else {
            label(
                ui,
                r(18., 20., 438., 29.),
                "Drop videos or a folder, or click Browse",
                16.,
                dim(ui),
                true,
                false,
            );
            if hit(ui, r(55., 53., 105., 40.), "Paste Video").clicked() {
                self.paste()
            }
            center(ui, r(55., 53., 105., 40.), "Paste Video", 14., dim(ui));
            if hit(ui, r(286., 53., 129., 40.), "Latest Recording").clicked() {
                if let Some(dir) = dirs::video_dir() {
                    self.load(vec![dir], true)
                }
            }
            center(
                ui,
                r(286., 53., 129., 40.),
                "Latest Recording",
                14.,
                dim(ui),
            );
            button(ui, r(160., 53., 123., 40.), "Browse File", false).clicked()
                || hit(ui, r(18., 10., 438., 41.), "Choose video files").clicked()
        };
        if browse {
            if let Some(files) = rfd::FileDialog::new()
                .add_filter("Video", &VIDEO)
                .pick_files()
            {
                self.load(files, false)
            }
        }
        panel(ui, full_row(113., 42.), 10, surface(ui), stroke(ui));
        for (i, name) in MODES.iter().enumerate() {
            let tab_width = (CONTENT - 8.) / 5.;
            let rect = r(GUTTER + 4. + i as f32 * tab_width, 117., tab_width, 34.);
            let active = i == self.mode;
            let disabled = if self.clips.len() > 1 { i != 4 } else { i == 4 };
            if disabled {
                center(ui, rect, name, 14., dim(ui).gamma_multiply(0.55))
            } else if active {
                button(ui, rect, name, true);
            } else {
                let b = hit(ui, rect, name);
                center(
                    ui,
                    rect,
                    name,
                    14.,
                    if b.hovered() { fg(ui) } else { dim(ui) },
                );
                if b.clicked() {
                    self.change_mode(i)
                }
            }
        }
    }
    fn controls(&mut self, ui: &mut Ui) {
        let source = self.clips.get(self.index).filter(|_| self.mode != 4);
        let crop_visible = |i: usize| i == 0 || source.is_none_or(|c| !c.matches_crop(i));
        let p = &mut self.prefs.current;
        let top = 183.;
        match self.mode {
            1 => {
                let [size, resolution, crop, fps, encoder, audio, info] =
                    fields(top, [80., 101., 68., 63., 102., 40., 40.]);
                input(ui, size, "Size (MB)", &mut p.size, "Source");
                combo(ui, resolution, "Resolution", &RES, &mut p.resolution);
                filtered_combo(ui, crop, "Crop", &CROPS, &mut p.crop, crop_visible);
                input(ui, fps, "FPS", &mut p.advanced_fps, "Off");
                encoder_input(
                    ui,
                    encoder,
                    &mut p.advanced_encoder,
                    &self.encoders,
                    self.encoder_rows.as_deref().unwrap_or_default(),
                );
                encoder_warning(ui, encoder, &p.advanced_encoder);
                if button(ui, audio, "☷", false)
                    .on_hover_text("Audio mixer")
                    .clicked()
                {
                    self.panel = "Audio mixer".into()
                }
                if button(ui, info, "ℹ", false).clicked() {
                    self.encoder_info()
                }
            }
            2 => {
                label(
                    ui,
                    r(GUTTER, 169., 408., FIELD_HEIGHT),
                    "Copies the original video at keyframes; no re-encoding.",
                    15.,
                    dim(ui),
                    false,
                    false,
                );
                if button(
                    ui,
                    r(434., 169., 126., FIELD_HEIGHT),
                    if p.mute {
                        "Remove audio"
                    } else {
                        "◁  Keep audio"
                    },
                    p.mute,
                )
                .clicked()
                {
                    p.mute = !p.mute
                }
            }
            3 => {
                let [format, target, fps, crop] = fields(top, [(CONTENT - 3. * GAP) / 4.; 4]);
                combo(
                    ui,
                    format,
                    "Output format",
                    &["GIF (.gif)", "WebP (.webp)"],
                    &mut p.format,
                );
                combo(
                    ui,
                    target,
                    "Target size",
                    &["5 MB", "10 MB", "20 MB"],
                    &mut p.gif_size,
                );
                combo(ui, fps, "FPS", &["15", "30", "50"], &mut p.gif_fps);
                filtered_combo(ui, crop, "Crop", &CROPS, &mut p.crop, crop_visible);
            }
            _ => {
                let [target, crop, fps, encoder_box, mute, normalize] =
                    fields(top, [120., 64., 82., 156., 40., 40.]);
                combo(ui, target, "Discord target", &TARGETS, &mut p.target);
                filtered_combo(ui, crop, "Crop", &CROPS, &mut p.crop, crop_visible);
                filtered_combo(
                    ui,
                    fps,
                    "FPS",
                    &["Source", "24", "30", "60"],
                    &mut p.fps,
                    |i| i == 0 || source.is_none_or(|c| [0., 24., 30., 60.][i] < c.fps() - 0.01),
                );
                // Keep Automatic distinct from a pinned encoder, even when
                // both currently resolve to the same device.
                let mut choices = self
                    .encoders
                    .iter()
                    .map(|v| v.1.as_str())
                    .collect::<Vec<_>>();
                let mut selected = self
                    .encoders
                    .iter()
                    .position(|x| x.0 == p.encoder)
                    .unwrap_or(choices.len());
                choices.push("Automatic");
                let unavailable;
                if !p.encoder.is_empty() && selected == self.encoders.len() {
                    unavailable = format!("{} (unavailable)", p.encoder);
                    selected = choices.len();
                    choices.push(&unavailable);
                }
                if combo(ui, encoder_box, "Encoder", &choices, &mut selected)
                    && selected <= self.encoders.len()
                {
                    p.encoder = self
                        .encoders
                        .get(selected)
                        .map(|x| x.0.clone())
                        .unwrap_or_default()
                }
                encoder_warning(
                    ui,
                    encoder_box,
                    if p.encoder.is_empty() {
                        &self.auto
                    } else {
                        &p.encoder
                    },
                );
                if button(ui, mute, if p.mute { "×" } else { "◁" }, p.mute)
                    .on_hover_text("Remove audio")
                    .clicked()
                {
                    p.mute = !p.mute
                }
                if button(ui, normalize, "≋", p.normalize)
                    .on_hover_text("Normalize audio")
                    .clicked()
                {
                    p.normalize = !p.normalize
                }
            }
        }
    }
    fn player(&mut self, ui: &mut Ui, offset: f32) {
        let area = full_row(231., 304. + offset);
        let Some(c) = self.clips.get(self.index) else {
            card(ui, area);
            center(ui, r(19., 345. + offset / 2., 540., 38.), "▷", 29., dim(ui));
            center(
                ui,
                r(19., 389. + offset / 2., 540., 32.),
                "No file selected",
                16.,
                dim(ui).gamma_multiply(0.6),
            );
            return;
        };
        let duration = c.duration;

        let start = c.start;
        let end = c.end;
        let resp = ui
            .interact(area, Id::new("preview"), Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::PointingHand);
        if resp.dragged() || resp.drag_stopped() {
            if let Some(pt) = resp.interact_pointer_pos() {
                self.scrub(
                    duration * ((pt.x - area.left()) / area.width()).clamp(0., 1.) as f64,
                    resp.drag_stopped(),
                )
            }
        }
        let c = &self.clips[self.index];
        // Give the preview background its own mesh. A button change above
        // the video should not invalidate a video-sized cached primitive.
        ui.painter()
            .with_clip_rect(area.expand(3.))
            .rect_filled(area, 13, C::BLACK);
        if let Some(tex) = &self.preview.texture {
            let sz = tex.size_vec2();
            let size = sz * (area.width() / sz.x).min(area.height() / sz.y);
            let dest = Rect::from_center_size(area.center(), size);
            Image::new(tex).paint_at(ui, dest);
            if self.mode != 2
                && self.prefs.current.crop > 0
                && !c.matches_crop(self.prefs.current.crop)
            {
                let (a, b) = CROPS[self.prefs.current.crop].split_once(':').unwrap();
                let ratio = a.parse::<f32>().unwrap() / b.parse::<f32>().unwrap();
                let w = size.x.min(size.y * ratio);
                let h = size.y.min(size.x / ratio);
                let inside = Rect::from_center_size(dest.center(), vec2(w, h));
                for cover in [
                    Rect::from_min_max(dest.min, inside.left_bottom()),
                    Rect::from_min_max(inside.right_top(), dest.max),
                    Rect::from_min_max(dest.min, inside.right_top()),
                    Rect::from_min_max(inside.left_bottom(), dest.max),
                ] {
                    ui.painter().rect_filled(cover, 0, C::from_black_alpha(130));
                }
                ui.painter().rect_stroke(
                    inside,
                    0,
                    Stroke::new(1.0_f32, C::WHITE),
                    StrokeKind::Inside,
                );
            }
        } else {
            center(
                ui,
                area,
                if self.preview.error {
                    "Preview unavailable"
                } else {
                    "Loading preview…"
                },
                15.,
                C::WHITE,
            )
        }
        // Mask the composited video, crop tint and guides at the outer frame.
        // A rectangular scissor alone leaves square corners on software renderers.
        static ARC: std::sync::OnceLock<[Vec2; 13]> = std::sync::OnceLock::new();
        let arc = ARC.get_or_init(|| {
            std::array::from_fn(|n| {
                let (sin, cos) = (std::f32::consts::FRAC_PI_2 * n as f32 / 12.).sin_cos();
                vec2(1. - cos, 1. - sin) * 13.
            })
        });
        let mut mask = Mesh::default();
        mask.vertices.reserve(56);
        mask.indices.reserve(144);
        let background = bg(ui);
        for (corner, dx, dy) in [
            (area.left_top(), 1., 1.),
            (area.right_top(), -1., 1.),
            (area.left_bottom(), 1., -1.),
            (area.right_bottom(), -1., -1.),
        ] {
            let base = mask.vertices.len() as u32;
            mask.colored_vertex(corner, background);
            for (n, delta) in arc.iter().enumerate() {
                mask.colored_vertex(corner + vec2(dx * delta.x, dy * delta.y), background);
                let n = n as u32;
                if n > 0 {
                    mask.add_triangle(base, base + n, base + n + 1);
                }
            }
        }
        ui.painter().add(mask);
        ui.painter().rect_stroke(
            area,
            13,
            Stroke::new(1.0_f32, stroke(ui)),
            StrokeKind::Inside,
        );
        let stamp = r(464., 502. + offset, 85., 25.);
        ui.painter().rect_filled(stamp, 7, C::from_black_alpha(188));
        center(
            ui,
            stamp,
            &format!(
                "{:.1}s / {:.1}s",
                self.preview.hint_time.unwrap_or(self.preview.at),
                duration
            ),
            14.,
            C::WHITE,
        );
        resp.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::Button,
                ui.is_enabled(),
                if self.preview.playing {
                    "Pause video"
                } else {
                    "Play video"
                },
            )
        });
        focus_outline(ui, &resp);
        if resp.hovered() {
            ui.painter()
                .circle_filled(area.center(), 23., C::from_black_alpha(145));
            center(
                ui,
                area,
                if self.preview.playing { "Ⅱ" } else { "▶" },
                21.,
                C::WHITE,
            )
        }
        let camera = r(area.right() - 47., area.top() + 10., 36., 34.);
        let shot = hit(ui, camera, "Save frame as PNG")
            .on_hover_text("Save frame as PNG · Ctrl/Cmd + Shift + S");
        ui.painter().rect_filled(
            camera,
            8,
            C::from_black_alpha(if shot.hovered() { 225 } else { 165 }),
        );
        icon(ui, camera, "Camera", C::WHITE);
        if shot.clicked() {
            self.snapshot(false);
        }
        if resp.clicked() && !shot.clicked() {
            self.toggle()
        }
        resp.context_menu(|ui| {
            if ui.button("Copy frame").clicked() {
                self.snapshot(true);
                ui.close()
            }
            if ui.button("Save frame as PNG…").clicked() {
                self.snapshot(false);
                ui.close()
            }
            if self.mode != 3 {
                ui.checkbox(&mut self.preview.sound, "Preview audio");
            }
        });
        let track_focused = ui.memory(|m| m.has_focus(Id::new("track")));
        let handle_focused = timeline_focused(ui) && !track_focused;
        if !self.busy
            && (!ui.ctx().egui_wants_keyboard_input() || track_focused || handle_focused)
            && self.panel.is_empty()
        {
            let key = |k| ui.input(|i| i.key_pressed(k));
            if shortcut_pressed(ui, Key::S, Modifiers::COMMAND | Modifiers::SHIFT) {
                self.snapshot(false);
            }
            if key(Key::Space) {
                self.toggle()
            }

            if key(Key::K) {
                self.seek(end, false)
            }
            if key(Key::J) {
                self.seek(start, false)
            }
            if key(Key::L) {
                self.seek(self.preview.at, true)
            }
            let nudge_left = shortcut_pressed(ui, Key::ArrowLeft, Modifiers::SHIFT);
            let nudge_right = shortcut_pressed(ui, Key::ArrowRight, Modifiers::SHIFT);
            if key(Key::Comma) || (!handle_focused && !nudge_left && key(Key::ArrowLeft)) {
                self.preview.step(ui.ctx(), &self.clips[self.index], -1)
            }
            if key(Key::Period) || (!handle_focused && !nudge_right && key(Key::ArrowRight)) {
                self.preview.step(ui.ctx(), &self.clips[self.index], 1)
            }
            let change = if key(Key::R) || key(Key::U) {
                Some((0., duration, false))
            } else if key(Key::I) {
                Some((self.preview.at, end, false))
            } else if key(Key::O) {
                Some((start, self.preview.at, true))
            } else if key(Key::OpenBracket) {
                Some((start - 0.1, end, false))
            } else if key(Key::CloseBracket) {
                Some((start, end + 0.1, true))
            } else if nudge_left || nudge_right {
                self.nudge_trim(self.active_end, nudge_right);
                None
            } else {
                None
            };
            if let Some((a, b, right)) = change {
                self.active_end = right;
                let c = &mut self.clips[self.index];
                c.trim(a, b, self.mode == 2);
                let time = if right { c.end } else { c.start };
                self.seek(time, false)
            }
        }
    }
    fn nudge_trim(&mut self, end: bool, forward: bool) {
        self.active_end = end;
        let c = &mut self.clips[self.index];
        let current = if end { c.end } else { c.start };
        let lossless = self.mode == 2;
        // An inward sub-frame step would snap straight back to the same keyframe.
        let time = if lossless {
            let Some(keys) = c
                .keys
                .as_ref()
                .and_then(|data| data["keyframe_times"].as_array())
            else {
                return;
            };
            if forward {
                let next =
                    keys.partition_point(|key| key.as_f64().unwrap_or(0.) <= current + 0.00001);
                keys.get(next)
                    .and_then(|key| key.as_f64())
                    .unwrap_or(c.duration)
            } else {
                let next =
                    keys.partition_point(|key| key.as_f64().unwrap_or(0.) < current - 0.00001);
                next.checked_sub(1)
                    .and_then(|i| keys[i].as_f64())
                    .unwrap_or(0.)
            }
        } else if forward {
            current + 0.02
        } else {
            current - 0.02
        };
        if end {
            c.trim(c.start, time, lossless)
        } else {
            c.trim(time, c.end, lossless)
        }
        let time = if end { c.end } else { c.start };
        self.seek(time, false);
    }
    fn scrub(&mut self, t: f64, done: bool) {
        self.hover_time = (!done).then_some(t);
        self.resume_seek |= self.preview.playing;
        if done && std::mem::take(&mut self.resume_seek) {
            self.seek(t, true);
            return;
        }
        // Forward reversals and releases even if they match the in-flight
        // target, so they supersede any movement queued behind that decode.
        if self.preview.at == t
            && !done
            && !self.preview.pending()
            && self.preview.hint_time.is_some()
        {
            return;
        }
        if let Some(c) = self.clips.get(self.index) {
            if done {
                self.preview.release(&self.app.1, c, t);
            } else if self.preview.pending()
                || self.preview.hint_time.is_some()
                || self.preview.last_frame != Some(t)
            {
                self.preview.drag(&self.app.1, c, t);
            }
        }
    }
    fn time_field(&mut self, ui: &mut Ui, rect: Rect, t: f64, end: bool) {
        let c = &self.clips[self.index];
        let invalid = &mut self.invalid_times[end as usize];
        if invalid.as_ref().is_some_and(|(old, _)| *old != t) {
            *invalid = None;
        }
        let clock = self.clock_labels;
        let mut value = t;
        let parsed = std::cell::Cell::new(None);
        let response = ui.put(
            rect,
            DragValue::new(&mut value)
                .speed(0.1)
                .range(0.0..=c.duration)
                .fixed_decimals(1)
                .update_while_editing(false)
                .custom_formatter(|v, _| {
                    invalid
                        .as_ref()
                        .map_or_else(|| timeline_label(v, clock), |(_, draft)| draft.clone())
                })
                .custom_parser(|text| {
                    let result = timeline_seconds(text)
                        .filter(|&v| v <= c.duration && if end { v > c.start } else { v < c.end });
                    parsed.set(Some(
                        result.ok_or_else(|| text.chars().take(32).collect::<String>()),
                    ));
                    result
                }),
        );
        if response.has_focus() || response.clicked() || response.dragged() {
            self.active_end = end;
        }
        let label = if end {
            "Trim end time"
        } else {
            "Trim start time"
        };
        let hint = "Enter seconds or h:mm:ss within the clip, with start before end.";
        let commit = parsed.take();
        let submitted = commit.is_some();
        if let Some(Err(draft)) = commit {
            *invalid = Some((t, draft));
        } else if value != t || submitted {
            *invalid = None;
            let c = &mut self.clips[self.index];
            if end {
                c.trim(c.start, value, self.mode == 2)
            } else {
                c.trim(value, c.end, self.mode == 2)
            }
            let time = if end { c.end } else { c.start };
            self.seek(time, false);
            named(response, label).on_hover_text(hint);
            return;
        } else if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
            *invalid = None;
        }
        if invalid.is_some() {
            ui.painter().rect_stroke(
                rect,
                6,
                Stroke::new(2.0_f32, ui.visuals().error_fg_color),
                StrokeKind::Inside,
            );
            let text = format!("Invalid {label}. {hint}");
            named(response, &text).on_hover_text(&text);
            if submitted {
                self.message(text);
            }
        } else {
            named(response, label).on_hover_text(hint);
        }
    }

    fn timeline(&mut self, ui: &mut Ui, offset: f32) {
        let y = 543. + offset;
        card(ui, full_row(y, 128.));
        let (a, b, d) = self
            .clips
            .get(self.index)
            .map(|c| (c.start, c.end, c.duration))
            .unwrap_or_default();
        let advanced = matches!(self.mode, 1 | 2);
        let lossless = self.mode == 2;
        label(
            ui,
            r(31., y + 7., 95., 26.),
            "TRIM VIDEO",
            14.,
            dim(ui),
            false,
            true,
        );
        label(
            ui,
            r(127., y + 7., 123., 26.),
            &format!("{:.1} sec · {:.1}%", b - a, 100. * (b - a) / d.max(0.001)),
            15.,
            fg(ui),
            false,
            false,
        );
        if lossless {
            label(
                ui,
                r(251., y + 7., 250., 26.),
                if self.loading_keys {
                    "Finding keyframes…"
                } else if self.clips.get(self.index).is_some_and(|c| c.keys.is_some()) {
                    "Keyframe aligned"
                } else {
                    "Keyframes unavailable"
                },
                13.,
                blue(ui),
                false,
                false,
            )
        }
        let row = |x, w| r(x, y + 36., w, 32.);
        let set_in = button(ui, row(30., 56.), "│‹ In", false).clicked();
        let set_out = button(ui, row(94., 56.), "›│Out", false).clicked();
        let shortcuts = !self.busy
            && self.panel.is_empty()
            && (!ui.ctx().egui_wants_keyboard_input() || timeline_focused(ui));
        let undo = button(ui, row(396., 32.), "↶", false)
            .on_hover_text("Undo")
            .clicked()
            || (shortcuts && shortcut_pressed(ui, Key::Z, Modifiers::COMMAND));
        let redo = button(ui, row(436., 32.), "↷", false)
            .on_hover_text("Redo")
            .clicked()
            || (shortcuts
                && (shortcut_pressed(ui, Key::Y, Modifiers::COMMAND)
                    || shortcut_pressed(ui, Key::Z, Modifiers::COMMAND | Modifiers::SHIFT)));
        if button(ui, row(476., 32.), "⇄", self.repeat)
            .on_hover_text("Loop playback")
            .clicked()
        {
            self.repeat = !self.repeat
        }
        if button(ui, row(158., 73.), "Reset", false)
            .on_hover_text("Reset trim")
            .clicked()
        {
            if let Some(c) = self.clips.get_mut(self.index) {
                c.trim(0., d, lossless);
            }
            self.zoom = 1.;
            self.timeline_center = None;
        }
        let opts = button(ui, row(516., 32.), "···", false);
        Popup::menu(&opts)
            .frame(
                Frame::new()
                    .inner_margin(14)
                    .corner_radius(12)
                    .fill(surface(ui))
                    .stroke((1., stroke(ui))),
            )
            .width(344.)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(316.);
                ui.spacing_mut().item_spacing.y = 8.;
                if !lossless {
                    let heading = control_row(ui, 20.);
                    label(ui, heading, "Snap interval", 15., fg(ui), false, true);
                    let group = control_row(ui, 34.);
                    for (i, (step, title)) in
                        [(0., "Off"), (0.1, "0.1 s"), (0.5, "0.5 s"), (1., "1 s")]
                            .into_iter()
                            .enumerate()
                    {
                        let rect = r(group.left() + 81. * i as f32, group.top(), 73., 34.);
                        if button(ui, rect, title, self.snap == step).clicked() {
                            self.snap = step
                        }
                    }
                    ui.add_space(2.);
                }
                let zoom = control_row(ui, 36.);
                let control = |x: f32, w: f32| r(zoom.right() - x, zoom.top(), w, 36.);
                label(ui, zoom, "Timeline zoom", 15., fg(ui), false, true);
                let previous = self.zoom;
                if named(button(ui, control(164., 36.), "−", false), "Zoom out")
                    .on_hover_text("Zoom out")
                    .clicked()
                {
                    self.zoom = (self.zoom / 1.25).max(1.);
                }
                if named(
                    button(ui, control(121., 78.), &format!("{:.1}×", self.zoom), false),
                    "Reset zoom",
                )
                .on_hover_text("Reset zoom")
                .clicked()
                {
                    self.zoom = 1.;
                }
                if named(button(ui, control(36., 36.), "+", false), "Zoom in")
                    .on_hover_text("Zoom in")
                    .clicked()
                {
                    self.zoom = (self.zoom * 1.25).min(100.);
                }
                if self.zoom != previous {
                    self.timeline_center = Some((a + b) * 0.5);
                }
                let note = control_row(ui, 18.);
                label(
                    ui,
                    note,
                    if cfg!(target_os = "macos") {
                        "Scroll to pan · ⌘ + scroll to zoom"
                    } else {
                        "Scroll to pan · Ctrl + scroll to zoom"
                    },
                    13.,
                    dim(ui),
                    false,
                    false,
                );
                ui.separator();
                option_switch(
                    ui,
                    "Show hours, minutes and seconds",
                    &mut self.clock_labels,
                );
                if self.mode != 3 {
                    option_switch(ui, "Play preview audio", &mut self.preview.sound);
                }
                ui.separator();
                let help = control_row(ui, 36.);
                if button(ui, help, "Keyboard shortcuts", false).clicked() {
                    self.panel = "Keyboard shortcuts".into();
                    ui.close();
                }
            });
        if let Some(c) = self.clips.get_mut(self.index) {
            if set_in {
                c.trim(self.preview.at, b, lossless)
            }
            if set_out {
                c.trim(a, self.preview.at, lossless)
            }
            if undo {
                if let Some(prev) = c.history.pop() {
                    c.redo.push((a, b));
                    (c.start, c.end) = prev
                }
            }
            if redo {
                if let Some(next) = c.redo.pop() {
                    c.history.push((a, b));
                    (c.start, c.end) = next
                }
            }
        }
        let clock = self.clock_labels;
        let x = if clock {
            142.
        } else if advanced {
            122.
        } else {
            96.
        };
        let w = 578. - 2. * x;
        for (left, t, is_in) in [
            (30., a, true),
            (
                if clock {
                    448.
                } else if advanced {
                    468.
                } else {
                    504.
                },
                b,
                false,
            ),
        ] {
            let rect = r(
                left,
                y + 79.,
                if clock {
                    100.
                } else if advanced {
                    80.
                } else {
                    58.
                },
                32.,
            );
            if advanced && d > 0. {
                self.time_field(ui, rect, t, !is_in);
            } else {
                let text = timeline_label(t, clock);
                if is_in {
                    label(ui, rect, &text, 15., dim(ui), false, false)
                } else {
                    ui.painter().text(
                        pos2(548., rect.center().y),
                        Align2::RIGHT_CENTER,
                        text,
                        FontId::proportional(15.),
                        dim(ui),
                    );
                }
            }
        }
        let bar = r(x, y + 92., w, 6.);
        let at = self.hover_time.unwrap_or(self.preview.at);
        if ui.is_enabled()
            && d > 0.
            && self.drag_origin.is_none()
            && ui.rect_contains_pointer(bar.expand2(vec2(5., 20.)))
        {
            let wheel = ui.input(|i| {
                i.events.iter().find_map(|e| match e {
                    Event::MouseWheel {
                        delta, modifiers, ..
                    } if delta.y != 0. => {
                        Some((delta.y.signum() as f64, modifiers.command || modifiers.ctrl))
                    }
                    _ => None,
                })
            });
            if let Some((sign, zoom)) = wheel {
                if zoom {
                    self.zoom = (self.zoom * 1.15_f64.powf(sign)).clamp(1., 100.);
                    self.timeline_center = Some((a + b) * 0.5)
                } else {
                    let center = self.timeline_center.unwrap_or((a + b) * 0.5);
                    self.timeline_center = Some((center - sign * 0.08 * d / self.zoom).clamp(0., d))
                }
            }
        }
        let span = d.max(0.001) / self.zoom;
        let first = if self.drag_origin.is_some() {
            self.drag_start
        } else {
            (self.timeline_center.unwrap_or((a + b) * 0.5) - span / 2.)
                .clamp(0., (d - span).max(0.))
        };
        let px = |t: f64| x + w * ((t - first) / span).clamp(0., 1.) as f32;
        if d > 0. {
            let drag = ui
                .interact(
                    bar.expand2(vec2(5., 20.)),
                    Id::new("track"),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::ResizeHorizontal);
            drag.widget_info(|| WidgetInfo::slider(ui.is_enabled(), at, "Playhead in seconds"));
            focus_outline(ui, &drag);
            drag.ctx.accesskit_node_builder(drag.id, |node| {
                node.set_min_numeric_value(0.);
                node.set_max_numeric_value(d);
                node.add_action(accesskit::Action::Increment);
                node.add_action(accesskit::Action::Decrement);
            });
            if ui.is_enabled() {
                // The player handles keyboard nudges, including Shift+Arrow trims.
                let delta = ui.input(|i| {
                    let action = |a| i.has_accesskit_action_request(drag.id, a);
                    i32::from(action(accesskit::Action::Increment))
                        - i32::from(action(accesskit::Action::Decrement))
                });
                if delta != 0 {
                    self.preview.step(ui.ctx(), &self.clips[self.index], delta);
                }
            }
            // egui can receive the first movement together with button-up.
            // In that frame there is neither a click nor a drag_started event.
            // Remember only presses owned by this timeline, never other widgets.
            let press_id = drag.id.with("primary_press");
            let (press, release) = ui.input(|i| {
                let position = |down| {
                    i.events.iter().rev().find_map(|event| match event {
                        Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            ..
                        } if *pressed == down => Some(*pos),
                        _ => None,
                    })
                };
                (position(true), position(false))
            });
            if let Some(from) = press {
                // For a fully coalesced drag, egui has already cleared the
                // pointer owner. Hit-test the press, not the release position.
                let on_track = ui.is_enabled()
                    && drag.rect.contains(from)
                    && (drag.is_pointer_button_down_on()
                        || (release.is_some()
                            && !Popup::is_any_open(ui.ctx())
                            && ui.ctx().layer_id_at(from) == Some(drag.layer_id)));
                ui.data_mut(|data| {
                    data.remove::<Pos2>(press_id);
                    if on_track {
                        data.insert_temp(press_id, from);
                    }
                });
            }
            let quick = release.and_then(|to| {
                ui.data_mut(|data| data.remove_temp::<Pos2>(press_id))
                    .filter(|from| {
                        ui.is_enabled()
                            && !drag.clicked()
                            && !drag.drag_stopped()
                            && from.distance(to) > 6.
                    })
                    .map(|from| (from, to))
            });
            let released = drag.drag_stopped() || quick.is_some();
            if let Some(pt) = quick
                .map(|(_, to)| to)
                .or_else(|| drag.interact_pointer_pos())
            {
                let target = first + span * ((pt.x - x) / w).clamp(0., 1.) as f64;
                if drag.drag_started() || quick.is_some() {
                    let from = quick
                        .map(|(from, _)| from.x)
                        .unwrap_or_else(|| ui.input(|i| i.pointer.press_origin().unwrap_or(pt).x));
                    self.drag = if a >= first && (from - px(a)).abs() < 9. {
                        TimelineDrag::Start
                    } else if b <= first + span && (from - px(b)).abs() < 9. {
                        TimelineDrag::End
                    } else if from > px(a)
                        && from < px(b)
                        && (from - px(at)).abs() > 6.
                        && b - a < d
                    {
                        TimelineDrag::Range(first + span * ((from - x) / w) as f64)
                    } else {
                        TimelineDrag::Playhead
                    };
                    if self.drag != TimelineDrag::Playhead {
                        self.active_end = self.drag == TimelineDrag::End;
                    }
                    self.drag_start = first;
                    self.drag_origin = Some((a, b))
                }
                if drag.clicked() {
                    self.scrub(target, true)
                } else if drag.dragged() || released {
                    let t = if !lossless && self.snap > 0. {
                        (target / self.snap).round() * self.snap
                    } else {
                        target
                    };
                    let mut position = t;
                    if self.drag != TimelineDrag::Playhead {
                        let c = &mut self.clips[self.index];
                        let orig = self.drag_origin.unwrap_or((a, b));
                        let bounds = match self.drag {
                            TimelineDrag::Start => (t.min((orig.1 - 0.01).max(0.)), orig.1),
                            TimelineDrag::End => (orig.0, t.max((orig.0 + 0.01).min(d))),
                            TimelineDrag::Range(anchor) => {
                                let start = orig.0 + (target - anchor);
                                let start = if !lossless && self.snap > 0. {
                                    (start / self.snap).round() * self.snap
                                } else {
                                    start
                                };
                                let length = orig.1 - orig.0;
                                let start = start.clamp(0., d - length);
                                (start, start + length)
                            }
                            TimelineDrag::Playhead => unreachable!(),
                        };
                        if let Some(range) = c.trim_bounds(bounds.0, bounds.1, lossless) {
                            if released {
                                (c.start, c.end) = orig;
                                c.trim(range.0, range.1, lossless);
                            } else {
                                (c.start, c.end) = range;
                            }
                        }
                        position = if self.drag == TimelineDrag::End {
                            c.end
                        } else {
                            c.start
                        };
                    }
                    self.scrub(position, released);
                    if released {
                        self.drag = TimelineDrag::Playhead;
                        self.drag_origin = None
                    }
                }
            }
        }
        // Use the bounds and playhead from this input event for the same paint.
        let (a, b) = self
            .clips
            .get(self.index)
            .map(|c| (c.start, c.end))
            .unwrap_or_default();
        let at = self.hover_time.unwrap_or(self.preview.at);
        let p = ui.painter();
        p.rect_filled(bar, 3, raised(ui));
        p.rect_filled(
            r(
                px(a),
                bar.top(),
                if d <= 0. { w } else { px(b) - px(a) },
                6.,
            ),
            3,
            if d > 0. { rgb(0x008aff) } else { rgb(0x195187) },
        );
        for (end, value) in [(false, a), (true, if d <= 0. { span } else { b })] {
            if value < first || value > first + span {
                continue;
            }
            let handle_x = px(value);
            let rect = r(handle_x - 3.5, y + 80., 7., 31.);
            if d > 0. {
                let id = Id::new(("trim", end));
                let handle = ui.interact(rect, id, Sense::focusable_noninteractive());
                let name = if end { "Trim end" } else { "Trim start" };
                handle.widget_info(|| WidgetInfo::slider(ui.is_enabled(), value, name));
                ui.ctx().accesskit_node_builder(id, |node| {
                    node.set_min_numeric_value(if end { a } else { 0. });
                    node.set_max_numeric_value(if end { d } else { b });
                    if !lossless {
                        node.set_numeric_value_step(0.02);
                    }
                    node.add_action(accesskit::Action::Increment);
                    node.add_action(accesskit::Action::Decrement);
                });
                focus_outline(ui, &handle);
                if handle.has_focus() {
                    self.active_end = end;
                    ui.memory_mut(|m| {
                        m.set_focus_lock_filter(
                            id,
                            EventFilter {
                                horizontal_arrows: true,
                                ..Default::default()
                            },
                        )
                    });
                }
                let adjust = |action, key| {
                    ui.input(|i| i.has_accesskit_action_request(id, action))
                        || (handle.has_focus() && shortcut_pressed(ui, key, Modifiers::NONE))
                };
                let delta = i32::from(adjust(accesskit::Action::Increment, Key::ArrowRight))
                    - i32::from(adjust(accesskit::Action::Decrement, Key::ArrowLeft));
                if ui.is_enabled() && delta != 0 {
                    self.nudge_trim(end, delta > 0);
                }
            }
            p.rect(
                rect,
                3,
                rgb(0x008aff),
                Stroke::new(1.0_f32, rgb(0x64b5ff)),
                StrokeKind::Inside,
            );
        }
        if d <= 0. {
            return;
        }
        // The moving playhead is independent of the trim handles and track.
        let p = p.with_clip_rect(bar.expand2(vec2(10., 26.)));
        p.vline(px(at), y + 75.0..=y + 115., Stroke::new(2.0_f32, fg(ui)));
        p.add(Shape::convex_polygon(
            vec![
                pos2(px(at) - 4., y + 75.),
                pos2(px(at) + 4., y + 75.),
                pos2(px(at), y + 81.),
            ],
            fg(ui),
            Stroke::NONE,
        ));
    }
    fn queue(&mut self, ui: &mut Ui, offset: f32) {
        card(ui, full_row(231., 372. + offset));
        label(
            ui,
            r(33., 247., 200., 23.),
            "BATCH QUEUE",
            12.,
            blue(ui),
            false,
            true,
        );
        label(
            ui,
            r(33., 269., 380., 26.),
            &format!("{} videos selected", self.clips.len()),
            18.,
            fg(ui),
            false,
            true,
        );
        if self.retry_available() {
            let count = self.clips.iter().filter(|c| c.retryable()).count();
            if button(
                ui,
                r(33., 302., 192., 30.),
                &format!("Retry unsuccessful ({count})"),
                false,
            )
            .clicked()
            {
                self.start_export(crate::media::BatchSelection::RetryAll);
                return;
            }
        } else {
            label(
                ui,
                r(33., 302., 409., 30.),
                "Drag items or use arrows to set the export order.",
                14.,
                dim(ui),
                false,
                false,
            );
        }
        label(
            ui,
            r(190., 247., 355., 23.),
            &batch_counts(&self.clips),
            13.,
            dim(ui),
            true,
            false,
        );
        if button(ui, r(455., 303., 90., 30.), "Clear queue", false).clicked() {
            self.clips.clear();
            self.leave_batch();
            return;
        }

        let mut action = None;
        let mut reorder = None;
        ui.scope_builder(
            UiBuilder::new().max_rect(r(34., 343., 511., 246. + offset)),
            |ui| {
                ui.spacing_mut().item_spacing.y = 5.;
                ScrollArea::vertical()
                    .id_salt("batch list")
                    .auto_shrink([false, false])
                    .show_rows(ui, 70., self.clips.len(), |ui, rows| {
                        for i in rows {
                            let c = &self.clips[i];
                            let (start, end) = self.prefs.current.batch_range(c.duration);
                            let (rect, b) =
                                ui.allocate_exact_size(vec2(495., 70.), Sense::click_and_drag());
                            b.widget_info(|| {
                                WidgetInfo::labeled(
                                    WidgetType::Button,
                                    ui.is_enabled(),
                                    format!(
                                        "Video {}, {}, {}, {} percent",
                                        i + 1,
                                        c.name(),
                                        c.phase,
                                        c.progress
                                    ),
                                )
                            });
                            focus_outline(ui, &b);
                            if b.drag_started() {
                                b.dnd_set_drag_payload(i)
                            }
                            if let Some(source) = b.dnd_release_payload::<usize>() {
                                reorder = Some((*source, i));
                            }
                            if b.dnd_hover_payload::<usize>().is_some() {
                                ui.painter().hline(
                                    rect.x_range(),
                                    rect.top(),
                                    Stroke::new(2.0_f32, blue(ui)),
                                );
                            }
                            let y = rect.top();
                            panel(
                                ui,
                                rect,
                                7,
                                raised(ui),
                                if i == self.index {
                                    blue(ui)
                                } else {
                                    stroke(ui)
                                },
                            );
                            if b.clicked() {
                                action = Some((i, 0))
                            }
                            center(ui, r(40., y, 45., 40.), &format!("{}", i + 1), 13., dim(ui));
                            label(
                                ui,
                                r(103., y + 6., 280., 22.),
                                c.name(),
                                14.,
                                fg(ui),
                                false,
                                true,
                            );
                            label(
                                ui,
                                r(103., y + 25., 280., 18.),
                                &metadata(c),
                                13.,
                                dim(ui),
                                false,
                                false,
                            );
                            label(
                                ui,
                                r(103., y + 43., 280., 18.),
                                &format!("{}  ·  {:.1}s – {:.1}s", c.phase, start, end),
                                13.,
                                dim(ui),
                                false,
                                false,
                            );
                            center(
                                ui,
                                r(386., y + 7., 45., 28.),
                                &format!("{}%", c.progress),
                                12.,
                                blue(ui),
                            );
                            b.on_hover_text(
                                format!("{}\n{}", c.path.display(), c.detail).trim_end(),
                            );
                            if c.retryable()
                                && button(ui, r(433., y + 39., 90., 26.), "Retry", false).clicked()
                            {
                                action = Some((i, 4));
                            }
                            for (j, txt) in ["↑", "↓", "×"].iter().enumerate() {
                                if button(
                                    ui,
                                    r(433. + j as f32 * 31., y + 7., 28., 30.),
                                    txt,
                                    false,
                                )
                                .clicked()
                                {
                                    action = Some((i, j + 1))
                                }
                            }
                        }
                    });
            },
        );
        if let Some((from, to)) = reorder.filter(|(from, _)| *from < self.clips.len()) {
            let c = self.clips.remove(from);
            self.clips.insert(to, c);
            self.index = to;
        }
        if let Some((i, act)) = action {
            match act {
                1 if i > 0 => {
                    self.clips.swap(i, i - 1);
                    self.index = i - 1;
                }
                2 if i + 1 < self.clips.len() => {
                    self.clips.swap(i, i + 1);
                    self.index = i + 1;
                }
                3 => {
                    self.clips.remove(i);
                    self.index = 0;
                    if self.clips.len() < 2 {
                        self.leave_batch()
                    }
                }
                4 => self.start_export(crate::media::BatchSelection::Retry(i)),
                _ => self.index = i,
            }
        }
        let profile = &mut self.prefs.current;
        for (x, name, val) in [
            (18., "Trim from start (s)", &mut profile.batch_start),
            (293., "Trim from end (s)", &mut profile.batch_end),
        ] {
            label(
                ui,
                r(x, 607. + offset, 267., 22.),
                name,
                15.,
                dim(ui),
                false,
                false,
            );
            named(
                ui.put(
                    r(x, 631. + offset, 267., FIELD_HEIGHT),
                    DragValue::new(val).speed(0.1).range(0.0..=f64::MAX),
                ),
                name,
            );
        }
    }
    fn output(&mut self, ui: &mut Ui, y: f32) {
        let p = &mut self.prefs.current;
        let was = p.destination;
        let [mut destination, action, close] = fields(699. + y, [240., 194., 92.]);
        if was == 3 {
            destination.max.x -= 80.;
        }
        let changed = combo(
            ui,
            destination,
            "Save to",
            &["Downloads", "Clip folder", "Ask when done", "Custom folder"],
            &mut p.destination,
        );
        if p.destination == 3
            && (changed
                || button(
                    ui,
                    r(186., 699. + y, 72., FIELD_HEIGHT),
                    &p.folder.file_name().unwrap_or_default().to_string_lossy(),
                    false,
                )
                .on_hover_text(p.folder.display().to_string())
                .clicked())
        {
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                p.folder = dir
            } else {
                p.destination = was
            }
        }
        combo(
            ui,
            action,
            "After export",
            &["Copy file", "Show in folder", "Do nothing"],
            &mut p.action,
        );
        let edge = dim(ui);
        let widgets = &mut ui.visuals_mut().widgets;
        widgets.inactive.corner_radius = 3.into();
        widgets.hovered.corner_radius = 3.into();
        widgets.active.corner_radius = 3.into();
        widgets.inactive.bg_stroke = Stroke::new(1.0_f32, edge);
        ui.put(
            close,
            Checkbox::new(&mut p.close, RichText::new("Close app").size(14.)),
        );
        let source = self.clips.get(self.index).filter(|_| self.mode != 4);
        let crop = if p.crop == 0 || source.is_some_and(|c| c.matches_crop(p.crop)) {
            "No crop"
        } else {
            CROPS[p.crop]
        };
        let fps =
            if p.fps == 0 || source.is_some_and(|c| [0., 24., 30., 60.][p.fps] >= c.fps() - 0.01) {
                "Keep source FPS".into()
            } else {
                format!("{} fps", [0, 24, 30, 60][p.fps])
            };
        let mb = [20, 50, 100, 500, 1024][p.target];
        let summary = match self.mode {
            1 => format!(
                "{} · {} · {crop} · {}",
                if p.size.is_empty() {
                    "Source bitrate".into()
                } else {
                    format!("{} MB", p.size)
                },
                RES[p.resolution],
                if p.advanced_fps.is_empty() {
                    "Keep source FPS".into()
                } else {
                    format!("{} fps", p.advanced_fps)
                }
            ),
            2 => "Original quality · keyframe-aligned trim".into(),
            3 => format!(
                "{} · up to {} MB · {crop} · {} fps",
                ["GIF", "WebP"][p.format],
                [5, 10, 20][p.gif_size],
                [15, 30, 50][p.gif_fps]
            ),
            4 => format!(
                "{} videos · Up to {mb} MB each · {crop} · {fps}",
                self.clips.len()
            ),
            _ => format!(
                "Up to {mb} MB · {} · {crop} · {fps}",
                ["480p", "720p", "1080p", "native res", "native res"][p.target]
            ),
        };
        label(
            ui,
            full_row(739. + y, 32.),
            if self.busy { &self.status } else { &summary },
            14.,
            dim(ui),
            true,
            false,
        );
        let row = |x, w| r(x, 823. + y, w, 36.);
        label(
            ui,
            row(GUTTER, 48.),
            concat!("v", env!("CARGO_PKG_VERSION")),
            14.,
            dim(ui).gamma_multiply(0.6),
            false,
            false,
        );
        if hit(ui, row(GUTTER, 48.), "About vidcord, updates and setup")
            .on_hover_text("Updates and setup")
            .clicked()
        {
            self.panel = "About vidcord".into()
        }
        for (i, (icon, link)) in [
            ("✉", "mailto:owner@vidcord.app"),
            ("◎", "https://vidcord.app/"),
            ("◉", "https://github.com/cyroz1/vidcord"),
            ("♥", "https://github.com/sponsors/cyroz1"),
        ]
        .iter()
        .enumerate()
        {
            let rect = row(66. + i as f32 * 36., 36.);
            let b =
                hit(ui, rect, ["Feedback", "Website", "GitHub", "Sponsor"][i]).on_hover_text(*link);
            center(
                ui,
                rect,
                icon,
                19.,
                if b.hovered() { blue(ui) } else { dim(ui) },
            );
            if b.clicked() {
                if i == 0 {
                    self.panel = "Feedback".into()
                } else {
                    let _ = open::that_detached(link);
                }
            }
        }
        center(ui, row(356., 36.), "☷", 19., dim(ui));
        let mut names = vec!["Autosave"];
        names.extend(self.prefs.presets.keys().map(String::as_str));
        names.push("Save current settings…");
        names.push("Manage presets…");
        let mut i = self
            .prefs
            .presets
            .values()
            .position(|v| v == p)
            .map_or(0, |n| n + 1);
        if combo(ui, row(400., 160.), "", &names, &mut i) {
            if i == names.len() - 2 || i == names.len() - 1 {
                self.panel = "Settings presets".into()
            } else if i != 0 {
                *p = self.prefs.presets[names[i]].clone();
                let mode = p.mode;
                if self.mode != 4 {
                    self.change_mode(mode)
                }
            }
        }
    }
    fn action(&mut self, ui: &mut Ui, y: f32) {
        let p = &self.prefs.current;
        let text = if self.cancelling {
            self.status.clone()
        } else if self.capturing {
            "Capturing frame…".into()
        } else if !self.busy && self.needs_webp_setup() {
            "Set up FFmpeg for animated WebP".into()
        } else if self.busy {
            format!("Cancel · {:.0}%", self.progress)
        } else {
            match self.mode {
                1 => "Compress Video".into(),
                2 => "Trim Without Re-encoding".into(),
                3 => format!(
                    "Create {} MB {}",
                    [5, 10, 20][p.gif_size],
                    ["GIF", "WebP"][p.format]
                ),
                4 => format!("Compress {} videos", self.clips.len()),
                _ => format!("Compress to {} MB", [20, 50, 100, 500, 1024][p.target]),
            }
        };
        let rect = full_row(771. + y, 44.);
        let enabled = self.ready() || self.busy;
        let fill = if enabled { rgb(0x1468cf) } else { raised(ui) };
        ui.painter().rect_filled(rect, 9, fill);
        if self.busy {
            ui.painter().rect_filled(
                r(
                    18.,
                    771. + y,
                    CONTENT * self.progress.clamp(0., 100.) / 100.,
                    44.,
                ),
                9,
                rgb(0x084b9e),
            );
        }
        center(
            ui,
            rect.translate(vec2(0., -1.)),
            &text,
            19.,
            if enabled { C::WHITE } else { dim(ui) },
        );
        if self.panel.is_empty() && enabled && hit(ui, rect, &text).clicked() {
            if self.busy {
                self.cancel()
            } else {
                self.request_export()
            }
        }
    }
    fn audio_mixer(&mut self, ui: &mut Ui) {
        let prefs = &mut self.prefs.current;
        option_switch(ui, "Mute audio", &mut prefs.mute);
        let Some(clip) = self.clips.get_mut(self.index) else {
            ui.label(
                RichText::new("Open a video to choose and mix its audio tracks.").color(dim(ui)),
            );
            return;
        };
        let tracks = clip.data["audio_tracks"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        if tracks.is_empty() {
            ui.label("This video has no audio tracks.");
            return;
        }
        let automatic = clip.standard_track().unwrap_or_default();
        ui.add_enabled_ui(!prefs.mute, |ui| {
            option_switch(ui, "Normalize volume", &mut prefs.normalize);
            if tracks.len() > 1 {
                ui.add_enabled_ui(clip.tracks.len() > 1, |ui| {
                    option_switch(ui, "Mix selected tracks into one", &mut prefs.merge);
                });
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.strong("Audio tracks");
                if ui
                    .selectable_label(clip.automatic_audio, "Automatic")
                    .on_hover_text("Use the first track unless another is at least 20% larger.")
                    .clicked()
                {
                    clip.automatic_audio = true;
                    clip.tracks = vec![automatic];
                }
                let all = clip.tracks.len() == tracks.len();
                if ui
                    .button(if all {
                        "Deselect all tracks"
                    } else {
                        "Select all tracks"
                    })
                    .clicked()
                {
                    clip.automatic_audio = false;
                    clip.tracks = if all {
                        Vec::new()
                    } else {
                        (0..tracks.len()).collect()
                    };
                }
            });
            let selection = if clip.automatic_audio {
                format!("Automatic · Track {}", automatic + 1)
            } else if clip.tracks.is_empty() {
                "Custom selection · No tracks · Silent export".into()
            } else if clip.tracks.len() == tracks.len() {
                "Custom selection · All tracks".into()
            } else {
                format!(
                    "Custom selection · {} of {} tracks",
                    clip.tracks.len(),
                    tracks.len()
                )
            };
            ui.label(RichText::new(selection).color(dim(ui)).size(14.));
            for (i, track) in tracks.iter().enumerate() {
                let mut checked = clip.tracks.contains(&i);
                let fallback = format!("Track {}", i + 1);
                let name = track["name"]
                    .as_str()
                    .filter(|n| !n.is_empty())
                    .unwrap_or(&fallback);
                let codec = track["codec"].as_str().unwrap_or("Audio").to_uppercase();
                let channels = track["channels"].as_u64().unwrap_or(2);
                let rate = track["bitrate_kbps"].as_f64().unwrap_or_default();
                Frame::new()
                    .fill(bg(ui))
                    .inner_margin(Margin::symmetric(12, 8))
                    .corner_radius(8)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 2.;
                        option_switch(ui, name, &mut checked);
                        let mut detail = format!("{codec}  ·  {channels} ch");
                        if rate > 0. {
                            detail.push_str(&format!("  ·  {rate:.0} kbps"));
                        }
                        ui.label(RichText::new(detail).color(dim(ui)).size(13.));
                    });
                if checked != clip.tracks.contains(&i) {
                    clip.automatic_audio = false;
                    if checked {
                        clip.tracks.push(i);
                        clip.tracks.sort_unstable();
                    } else {
                        clip.tracks.retain(|v| *v != i)
                    }
                }
            }
        });
    }
    fn encoder_browser(&mut self, ui: &mut Ui, height: f32) {
        let tabs = control_row(ui, 36.);
        for (i, text) in ["In vidcord", "All FFmpeg encoders"].iter().enumerate() {
            let rect = Rect::from_min_size(tabs.min + vec2(i as f32 * 220., 0.), vec2(212., 36.));
            if button(ui, rect, text, self.all_encoders == (i == 1)).clicked() {
                self.all_encoders = i == 1;
                self.encoder_query.clear();
            }
        }
        let search = ui.add_sized(
            [432., 38.],
            TextEdit::singleline(&mut self.encoder_query)
                .hint_text("Search by name or description")
                .margin(Margin::symmetric(10, 8))
                .char_limit(100),
        );
        named(search, "Search encoders");
        let query = self.encoder_query.trim().to_lowercase();
        let rows = self.encoder_rows.as_deref().unwrap_or_default();
        let mut entries = Vec::new();
        if self.all_encoders {
            entries.extend(
                rows.iter()
                    .map(|(name, desc)| (name.as_str(), desc.as_str())),
            );
        } else {
            for (name, label) in &self.encoders {
                let description = rows.iter().find(|(key, _)| key == name).map_or_else(
                    || label.split(" (").next().unwrap_or(label),
                    |(_, desc)| desc.as_str(),
                );
                entries.push((name.as_str(), description));
            }
        }
        entries.retain(|(name, desc)| {
            query.is_empty()
                || name.to_lowercase().contains(&query)
                || desc.to_lowercase().contains(&query)
        });
        let selectable = !self.all_encoders && self.mode == 1;
        let hint = if selectable {
            "Select an encoder to use for Advanced export."
        } else if self.all_encoders {
            "Includes encoders unavailable for export in vidcord."
        } else {
            "Available for video export on this computer."
        };
        ui.label(RichText::new(hint).color(dim(ui)).size(14.));
        // Keep the header and search box stationary while filtering or switching tabs.
        let list_height = (height - 130.).min((self.encoders.len() as f32 * 72.).clamp(240., 390.));
        ScrollArea::vertical()
            .id_salt(("encoder list", self.all_encoders, &query))
            .auto_shrink([false, false])
            .min_scrolled_height(list_height)
            .max_height(list_height)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.;
                if entries.is_empty() {
                    let msg = if self.encoder_rows.is_none() {
                        "Loading encoders…"
                    } else if query.is_empty() {
                        "No video encoders found. Check FFmpeg setup."
                    } else {
                        "No matches. Try a different name."
                    };
                    ui.label(msg);
                }
                for (name, desc) in entries {
                    let desc = desc.split(" (codec ").next().unwrap_or(desc);
                    let desc = desc
                        .strip_prefix(name)
                        .and_then(|s| s.strip_prefix(' '))
                        .unwrap_or(desc);
                    let selected = selectable && self.prefs.current.advanced_encoder == name;
                    let card = Frame::new()
                        .stroke((1., if selected { blue(ui) } else { bg(ui) }))
                        .fill(bg(ui))
                        .inner_margin(Margin::symmetric(12, 9))
                        .corner_radius(8)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing.y = 3.;
                            ui.label(RichText::new(name).strong().color(fg(ui)).size(15.));
                            ui.add(Label::new(RichText::new(desc).size(14.).color(dim(ui))).wrap());
                        });
                    if selectable {
                        let select = hit(ui, card.response.rect, name);
                        if select.hovered() {
                            ui.painter().rect_stroke(
                                select.rect,
                                8,
                                (1., blue(ui)),
                                StrokeKind::Inside,
                            );
                        }
                        if select.clicked() {
                            self.prefs.current.advanced_encoder = name.into();
                            self.panel.clear();
                        }
                    }
                }
            });
    }
    fn dialog(&mut self, ui: &mut Ui) {
        if self.panel.is_empty() {
            return;
        }
        let title = self.panel.clone();
        let max_height = (ui.ctx().content_rect().height() - 144.).min(520.);
        let id = Id::new(("editor dialog", &title));
        let modal = Modal::new(id)
            .area(Modal::default_area(id).default_size(vec2(470.,max_height+110.)))
            .frame(Frame::new().inner_margin(18).corner_radius(14).fill(surface(ui)).stroke((1.,stroke(ui))))
            .backdrop_color(C::from_black_alpha(110))
            .show(ui.ctx(), |ui| {
                ui.spacing_mut().item_spacing=vec2(9.,10.);
                ui.set_width(432.);
                let header=control_row(ui,36.);
                label(ui,Rect::from_min_max(header.min,header.max-vec2(44.,0.)),&title,19.,fg(ui),false,true);
                let close=Rect::from_min_size(header.right_top()-vec2(36.,0.),Vec2::splat(36.));
                if button(ui,close,"Close dialog",false).on_hover_text("Close (Esc)").clicked(){
                    self.panel.clear();
                    return;
                }
                if title=="Encoders" {
                    self.encoder_browser(ui,max_height);
                    return;
                }
                ui.separator();
                ScrollArea::vertical().id_salt("dialog content").max_height(max_height).show(ui,|ui|match title.as_str(){
                "Keyboard shortcuts"=>{
                    let modifier = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" };
                    let undo = format!("{modifier} + Z");
                    let redo = format!("{modifier} + Shift + Z");
                    let save = format!("{modifier} + Shift + S");
                    ui.set_min_width(ui.available_width());
                    for (action, keys) in [
                        ("Play or pause", "Space"),
                        ("Resume playback", "L"),
                        ("Step one frame", ",  /  ."),
                        ("Go to start or end", "J  /  K"),
                        ("Set trim in or out", "I  /  O"),
                        ("Expand selection", "[  /  ]"),
                        ("Nudge trim handle", "Shift + ← / →"),
                        ("Reset trim", "R  /  U"),
                        ("Undo", &undo),
                        ("Redo", &redo),
                        ("Save frame", &save),
                        ("Paste video", &format!("{modifier} + V")),
                    ] {
                        ui.horizontal(|ui| {
                            ui.add_sized([178., 31.], Label::new(action).halign(Align::Min));
                            Frame::new().fill(bg(ui)).corner_radius(6).inner_margin(Margin::symmetric(10, 5)).show(ui, |ui| {
                                ui.label(RichText::new(keys).color(blue(ui)));
                            });
                        });
                    }
                }
                "Keep original quality?" => {
                    ui.label("This clip may already fit. Lossless Trim keeps the original streams. Cuts snap to nearby keyframes, so choose your trim points again.");
                    ui.horizontal(|ui| {
                        if ui.button("Keep original quality").clicked() {
                            let mb = self.clips[self.index].copy_offer(&self.prefs.current, self.mode);
                            self.panel.clear();
                            self.change_mode(2);
                            let c = &mut self.clips[self.index];
                            c.fallback_mb = mb;
                            c.trim(0., c.duration, false);
                        }
                        if ui.button("Compress anyway").clicked() {
                            self.panel.clear();
                            self.export();
                        }
                    });
                }

                "About vidcord"=>{
                    ui.label(concat!("vidcord ",env!("CARGO_PKG_VERSION")));
                    ui.label(self.preview.backend_label());
                    if ui.button("Check for updates").clicked(){self.check_updates()}
                    if ui.button("FFmpeg setup").clicked(){self.panel="FFmpeg setup".into()}
                    if ui.button("Available encoders").clicked(){self.encoder_info()}
                    #[cfg(not(target_os="macos"))]
                    if ui.button("Add this executable to Open With for my account").clicked(){
                        let app=self.app.clone();
                        self.runtime.spawn_blocking(move||app.send(crate::events::Event::Message(crate::integration::register().map_or_else(|e|e.to_string(),|_|"Open With registered".into()))));
                        self.panel.clear();
                    }
                }
                "Updates"=>{
                    ui.label(&self.update_message);
                    ui.label("Updates use the verified installer for your platform.");
                    if self.update.is_some() && ui.button("Download verified update").clicked(){self.install_release()}
                    if self.release_version.is_some() && ui.button("Skip this release").clicked(){
                        self.prefs.update_dismissed_version=self.release_version.clone();
                        self.panel.clear();
                    }
                    if ui.button("View releases").clicked(){let _=open::that_detached("https://github.com/cyroz1/vidcord/releases");}
                }
                "FFmpeg setup"=>{
                    ui.label("vidcord needs FFmpeg and FFprobe.");
                    if self.needs_webp_setup() {
                        ui.label("Animated WebP requires the libwebp_anim encoder. Install a compatible FFmpeg build or select GIF.");
                    }
                    ui.label(&self.install_message);
                    let title=if self.installing{"Installing…"}else if self.privileged{"Continue with administrator authorization"}else if cfg!(windows){"Install Gyan.FFmpeg with winget and accept package agreements"}else if cfg!(target_os="macos"){"Install ffmpeg-full with Homebrew"}else{"Install FFmpeg"};
                    if ui.add_enabled(!self.installing,Button::new(title)).clicked(){self.install_tools(self.privileged)}
                    let can_check=!self.installing && !self.importing && !self.busy;
                    if ui.add_enabled(can_check,Button::new("Check again")).clicked(){self.check_tools(None)}
                    #[cfg(windows)]
                    if ui.add_enabled(can_check,Button::new("Choose trusted FFmpeg folder…")).on_hover_text("Runs FFmpeg and FFprobe from the selected installation.").clicked(){
                        if let Some(folder)=rfd::FileDialog::new().set_title("Choose a trusted FFmpeg installation").pick_folder(){
                            self.check_tools(Some(folder))
                        }
                    }
                    if ui.button("Setup guide").clicked(){let _=open::that_detached(crate::encoders::SETUP_GUIDE);}
                }
                "Feedback"=>{
                    ui.label("Description (optional). Reports include your OS, app version and recent logs, which may contain file paths. A local copy is saved when possible and deleted after a successful send.");
                    named(ui.add_enabled(!self.sending,TextEdit::multiline(&mut self.description).desired_width(f32::INFINITY).desired_rows(6).char_limit(8192)),"Feedback description");
                    if ui.add_enabled(!self.sending,Button::new(if self.sending{"Sending…"}else{"Send report"})).clicked(){self.feedback()}
                    if let Some(report) = &self.failed_report {
                        ui.label("Sending failed. Review the report and logs in your mail app before sending.");
                        if !report.report_path.is_empty() {
                            ui.label("Full report saved to");
                            ui.add(Label::new(&report.report_path).wrap().selectable(true));
                        }
                        if ui.button("Open failed report in mail app").clicked() && open::that_detached(draft_email(&report.subject,&report.body).as_str()).is_err() {
                            self.message("Could not open the mail app. Check your default email application.");
                        }
                    }
                    if ui.button("Email description without logs").clicked(){
                        let _=open::that_detached(draft_email("vidcord feedback",&self.description).as_str());
                    }
                }
                "Settings presets" => {
                    ui.horizontal(|ui| {
                        named(ui.text_edit_singleline(&mut self.name),"Preset name");
                        if ui.button("Save").clicked() && !self.name.trim().is_empty() {
                            self.prefs
                                .presets
                                .insert(self.name.trim().into(), self.prefs.current.clone());
                            self.name.clear()
                        }
                    });
                    self.prefs.presets.retain(|k, _| {
                        ui.horizontal(|ui| {
                            ui.label(k);
                            !ui.button("Delete").clicked()
                        })
                        .inner
                    });
                }
                "Audio mixer" => self.audio_mixer(ui),
                _ => {}
                });
            });
        if self.panel == title && modal.should_close() {
            self.panel.clear()
        }
    }
}

// Shrink the player before shrinking text on short or high-DPI displays.
fn fit_window(monitor: Vec2, _batch: bool) -> (f32, f32) {
    let available = (monitor.y - 65.).max(1.);
    let height = (available / 0.8).floor().clamp(705., 869.);
    let scale = 0.8_f32
        .min(available / height)
        .min((monitor.x - 10.) / 578.)
        .max(0.32);
    (height, scale)
}
#[test]
fn monitor_reflow_preserves_controls_and_restores_full_height() {
    for dpi in [1., 1.25, 1.5, 2.] {
        for batch in [true, false] {
            let monitor = vec2(1920., 1080.) / dpi;
            let (h, s) = fit_window(monitor, batch);
            assert!(h * s <= monitor.y - 64.9);
            assert!(578. * s <= monitor.x - 9.9);
        }
    }
    assert_eq!(fit_window(vec2(1280., 720.), false), (818., 0.8));
    assert_eq!(fit_window(vec2(1920., 1080.), false), (869., 0.8));
}

#[test]
fn hevc_warning_matches_software_and_hardware_encoders() {
    for name in ["libx265", "hevc_nvenc", "HEVC_AMF", "h265_vulkan"] {
        assert!(is_hevc(name));
    }
    for name in ["libx264", "h264_qsv", "av1_nvenc", ""] {
        assert!(!is_hevc(name));
    }
}

#[test]
fn feedback_draft_preserves_diagnostics_and_special_characters() {
    let subject = "vidcord & logs";
    let body = "a+b #1\nC:/clips/é?x=1&bcc=example";
    let draft = draft_email(subject, body);
    assert!(!draft.as_str().contains('+'));
    assert_eq!(
        draft.query_pairs().into_owned().collect::<Vec<_>>(),
        vec![
            ("subject".to_owned(), subject.to_owned()),
            ("body".to_owned(), body.to_owned())
        ]
    );
}
