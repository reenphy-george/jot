//! The top-bar icon (StatusNotifierItem): a lowercase j whose dot is speaking.
//! Click: a short menu. Double-click: open Jot.

use crate::app::Msg;

const WHITE: (f64, f64, f64) = (0.95, 0.95, 0.96);
const ORANGE: (f64, f64, f64) = (0.91, 0.38, 0.18);

pub struct JotTray {
    pub tx: async_channel::Sender<Msg>,
    pub pending: usize,
    pub listening: bool,
    pub show_count: bool,
    /// A newer version that can be installed.
    pub update: Option<String>,
}

#[derive(Debug)]
pub enum TrayAction {
    Open,
    ToggleListening,
    Settings,
    Quit,
    Update,
}

impl JotTray {
    fn send(&self, a: TrayAction) {
        let _ = self.tx.try_send(Msg::Tray(a));
    }
}

impl ksni::Tray for JotTray {
    fn id(&self) -> String {
        "jot".into()
    }

    fn title(&self) -> String {
        "Jot".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let dot = self.pending > 0 && !self.show_count;
        [22, 32, 48]
            .into_iter()
            .map(|size| glyph(size, self.listening, dot))
            .collect()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: "Jot".into(),
            description: match self.pending {
                0 => "All clear".into(),
                1 => "1 pending task".into(),
                n => format!("{n} pending tasks"),
            },
            ..Default::default()
        }
    }

    fn x_ayatana_label(&self) -> String {
        if self.show_count && self.pending > 0 { self.pending.to_string() } else { String::new() }
    }

    fn x_ayatana_label_guide(&self) -> String {
        "99".into()
    }

    // Double-click (GNOME) or left click (KDE and others).
    fn activate(&mut self, _x: i32, _y: i32) {
        self.send(TrayAction::Open);
    }

    // Middle click.
    fn secondary_activate(&mut self, _x: i32, _y: i32) {
        self.send(TrayAction::ToggleListening);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        let mut items: Vec<ksni::MenuItem<Self>> = Vec::new();
        if let Some(v) = &self.update {
            items.push(
                StandardItem {
                    label: format!("Update to Jot {v}…"),
                    icon_name: "software-update-available".into(),
                    activate: Box::new(|t: &mut Self| t.send(TrayAction::Update)),
                    ..Default::default()
                }
                .into(),
            );
            items.push(ksni::MenuItem::Separator);
        }
        items.extend([
            StandardItem {
                label: "Open Jot".into(),
                activate: Box::new(|t: &mut Self| t.send(TrayAction::Open)),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: if self.listening { "Stop Listening".into() } else { "Start Listening".into() },
                activate: Box::new(|t: &mut Self| t.send(TrayAction::ToggleListening)),
                ..Default::default()
            }
            .into(),
            ksni::MenuItem::Separator,
            StandardItem {
                label: "Settings…".into(),
                activate: Box::new(|t: &mut Self| t.send(TrayAction::Settings)),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Quit Jot".into(),
                activate: Box::new(|t: &mut Self| t.send(TrayAction::Quit)),
                ..Default::default()
            }
            .into(),
        ]);
        items
    }
}

/// The glyph for the indicator, as ARGB32 in network byte order.
pub fn glyph(size: i32, listening: bool, dot: bool) -> ksni::Icon {
    let mut surface = draw(size, listening, dot, None);
    let stride = surface.stride() as usize;
    let Ok(data) = surface.data() else { return ksni::Icon { width: 0, height: 0, data: Vec::new() } };
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size as usize {
        for x in 0..size as usize {
            // Cairo stores premultiplied BGRA (little-endian); SNI wants straight ARGB.
            let p = &data[y * stride + x * 4..y * stride + x * 4 + 4];
            let a = p[3];
            let un = |c: u8| if a == 0 { 0 } else { ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8 };
            out.extend_from_slice(&[a, un(p[2]), un(p[1]), un(p[0])]);
        }
    }
    ksni::Icon { width: size, height: size, data: out }
}

/// Draws the glyph (designed on a 24-unit grid) at `size` pixels. `badge` puts a count in the corner,
/// for tray icons that can't show a label beside them.
pub fn draw(size: i32, listening: bool, dot: bool, badge: Option<usize>) -> cairo::ImageSurface {
    let size = size.max(1);
    let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, size, size).expect("surface");
    if let Ok(cr) = cairo::Context::new(&surface) {
        let s = size as f64 / 24.0;
        cr.scale(s, s);
        let (r, g, b) = if listening { ORANGE } else { WHITE };
        cr.set_source_rgb(r, g, b);
        cr.set_line_cap(cairo::LineCap::Round);

        // Stem
        cr.set_line_width(2.6);
        cr.move_to(12.5, 10.0);
        cr.line_to(12.5, 17.5);
        cr.curve_to(12.5, 20.0, 10.8, 21.0, 8.6, 20.3);
        let _ = cr.stroke();

        // The j's dot
        cr.arc(12.5, 5.6, 1.9, 0.0, std::f64::consts::TAU);
        let _ = cr.fill();

        // The sound it makes
        cr.set_line_width(1.6);
        cr.move_to(15.6, 3.6);
        cr.curve_to(16.47, 4.93, 16.47, 6.27, 15.6, 7.6);
        let _ = cr.stroke();

        // Pending tasks
        if dot && !listening {
            let (r, g, b) = ORANGE;
            cr.set_source_rgb(r, g, b);
            cr.arc(19.9, 19.1, 3.6, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
        }

        // The count, as a badge in the bottom-right corner
        if let Some(n) = badge.filter(|n| *n > 0 && !listening) {
            let text = if n > 9 { "9+".to_string() } else { n.to_string() };
            let (w, h) = (if text.len() > 1 { 13.0 } else { 10.0 }, 10.0);
            let (cx, cy) = (24.0 - w / 2.0, 24.0 - h / 2.0);
            let (r, g, b) = ORANGE;
            cr.set_source_rgb(r, g, b);
            cr.new_sub_path();
            cr.arc(cx + w / 2.0 - h / 2.0, cy, h / 2.0, -std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2);
            cr.arc(cx - w / 2.0 + h / 2.0, cy, h / 2.0, std::f64::consts::FRAC_PI_2, 3.0 * std::f64::consts::FRAC_PI_2);
            cr.close_path();
            let _ = cr.fill();
            cr.set_source_rgb(1.0, 1.0, 1.0);
            cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
            cr.set_font_size(8.0);
            if let Ok(ext) = cr.text_extents(&text) {
                cr.move_to(cx - ext.width() / 2.0 - ext.x_bearing(), cy - ext.height() / 2.0 - ext.y_bearing());
                let _ = cr.show_text(&text);
            }
        }
    }
    surface.flush();
    surface
}
