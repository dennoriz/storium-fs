use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Stroke, Vec2};

#[derive(Clone, Copy)]
pub enum IconKind {
    StoriumLogo,
    Plus,
    Pause,
    Play,
    Rescan,
    Overview,
    Log,
    Folder,
    File,
    UpArrow,
    ChevronDown,
    ChevronRight,
    Dots,
    Sun,
    Moon,
}

pub fn draw_icon(painter: &egui::Painter, rect: Rect, kind: IconKind, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height());
    let stroke = Stroke::new((s * 0.13).max(1.3), color);

    match kind {
        IconKind::StoriumLogo => {
            let r = s * 0.42;
            let pts = vec![
                Pos2::new(c.x, c.y - r),
                Pos2::new(c.x + r, c.y),
                Pos2::new(c.x, c.y + r),
                Pos2::new(c.x - r, c.y),
            ];
            painter.add(egui::Shape::convex_polygon(pts, Color32::TRANSPARENT, stroke));
            painter.circle_filled(c, s * 0.14, color);
        }
        IconKind::Plus => {
            let r = s * 0.34;
            painter.line_segment([Pos2::new(c.x - r, c.y), Pos2::new(c.x + r, c.y)], stroke);
            painter.line_segment([Pos2::new(c.x, c.y - r), Pos2::new(c.x, c.y + r)], stroke);
        }
        IconKind::Pause => {
            let bw = (s * 0.16).max(2.0);
            let bh = s * 0.56;
            let gap = s * 0.14;
            let left = Rect::from_center_size(Pos2::new(c.x - gap - bw * 0.5, c.y), Vec2::new(bw, bh));
            let right = Rect::from_center_size(Pos2::new(c.x + gap + bw * 0.5, c.y), Vec2::new(bw, bh));
            painter.rect_filled(left, CornerRadius::same(1), color);
            painter.rect_filled(right, CornerRadius::same(1), color);
        }
        IconKind::Play => {
            let r = s * 0.34;
            let pts = vec![
                Pos2::new(c.x - r * 0.6, c.y - r),
                Pos2::new(c.x + r, c.y),
                Pos2::new(c.x - r * 0.6, c.y + r),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        IconKind::Rescan => {
            let r = s * 0.34;
            let mut pts = Vec::new();
            for i in 0..=14 {
                let a = -0.3 + (i as f32 / 14.0) * (std::f32::consts::PI * 1.55);
                pts.push(Pos2::new(c.x + r * a.cos(), c.y + r * a.sin()));
            }
            painter.add(egui::Shape::line(pts, stroke));
            let tip = Pos2::new(c.x + r * (-0.3_f32).cos(), c.y + r * (-0.3_f32).sin());
            painter.line_segment([tip, Pos2::new(tip.x - s * 0.18, tip.y - s * 0.04)], stroke);
            painter.line_segment([tip, Pos2::new(tip.x - s * 0.02, tip.y - s * 0.20)], stroke);
        }
        IconKind::Overview => {
            let r = s * 0.36;
            painter.circle_stroke(c, r, stroke);
            painter.circle_filled(c, r * 0.42, color);
        }
        IconKind::Log => {
            let r = s * 0.36;
            painter.circle_stroke(c, r, stroke);
            painter.line_segment([c, Pos2::new(c.x, c.y - r * 0.55)], stroke);
            painter.line_segment([c, Pos2::new(c.x + r * 0.45, c.y + r * 0.15)], stroke);
        }
        IconKind::Folder => {
            let w = s * 0.88;
            let h = s * 0.66;
            let top_left = Pos2::new(c.x - w * 0.5, c.y - h * 0.5);
            let tab = Rect::from_min_size(top_left, Vec2::new(w * 0.45, h * 0.26));
            painter.rect_filled(tab, CornerRadius::same(1), Color32::from_rgb(230, 182, 62));
            let body = Rect::from_min_size(
                Pos2::new(top_left.x, top_left.y + h * 0.16),
                Vec2::new(w, h * 0.84),
            );
            painter.rect_filled(body, CornerRadius::same(2), Color32::from_rgb(245, 201, 86));
        }
        IconKind::File => {
            let w = s * 0.64;
            let h = s * 0.78;
            let r = Rect::from_center_size(c, Vec2::new(w, h));
            painter.rect_stroke(r, CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
            painter.line_segment(
                [
                    Pos2::new(r.left() + w * 0.25, c.y - h * 0.1),
                    Pos2::new(r.right() - w * 0.25, c.y - h * 0.1),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(r.left() + w * 0.25, c.y + h * 0.16),
                    Pos2::new(r.right() - w * 0.25, c.y + h * 0.16),
                ],
                stroke,
            );
        }
        IconKind::UpArrow => {
            let r = s * 0.34;
            painter.line_segment([Pos2::new(c.x, c.y + r), Pos2::new(c.x, c.y - r)], stroke);
            painter.line_segment([Pos2::new(c.x, c.y - r), Pos2::new(c.x - r * 0.65, c.y - r * 0.2)], stroke);
            painter.line_segment([Pos2::new(c.x, c.y - r), Pos2::new(c.x + r * 0.65, c.y - r * 0.2)], stroke);
        }
        IconKind::ChevronDown => {
            let r = s * 0.24;
            painter.line_segment(
                [Pos2::new(c.x - r, c.y - r * 0.45), Pos2::new(c.x, c.y + r * 0.55)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x, c.y + r * 0.55), Pos2::new(c.x + r, c.y - r * 0.45)],
                stroke,
            );
        }
        IconKind::ChevronRight => {
            let r = s * 0.22;
            painter.line_segment(
                [Pos2::new(c.x - r * 0.45, c.y - r), Pos2::new(c.x + r * 0.55, c.y)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x + r * 0.55, c.y), Pos2::new(c.x - r * 0.45, c.y + r)],
                stroke,
            );
        }
        IconKind::Dots => {
            let d = s * 0.28;
            let r = (s * 0.09).max(1.4);
            painter.circle_filled(Pos2::new(c.x - d, c.y), r, color);
            painter.circle_filled(c, r, color);
            painter.circle_filled(Pos2::new(c.x + d, c.y), r, color);
        }
        IconKind::Sun => {
            let r = s * 0.22;
            painter.circle_stroke(c, r, stroke);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                let p0 = Pos2::new(c.x + (r + s * 0.1) * a.cos(), c.y + (r + s * 0.1) * a.sin());
                let p1 = Pos2::new(c.x + (r + s * 0.2) * a.cos(), c.y + (r + s * 0.2) * a.sin());
                painter.line_segment([p0, p1], stroke);
            }
        }
        IconKind::Moon => {
            let r = s * 0.34;
            let mut pts = Vec::new();
            for i in 0..=14 {
                let a = 0.6 + (i as f32 / 14.0) * (std::f32::consts::PI * 1.45);
                pts.push(Pos2::new(c.x + r * a.cos(), c.y + r * a.sin()));
            }
            painter.add(egui::Shape::line(pts, stroke));
        }
    }
}

pub fn icon(ui: &mut egui::Ui, size: f32, kind: IconKind, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    draw_icon(ui.painter(), rect, kind, color);
    resp
}

pub fn icon_button(
    ui: &mut egui::Ui,
    kind: IconKind,
    text: &str,
    fill: Color32,
    fg: Color32,
) -> egui::Response {
    icon_button_sized(ui, kind, text, fill, fg, 34.0, 13.0, Vec2::new(13.0, 7.0), 6.0)
}

pub fn compact_icon_button(
    ui: &mut egui::Ui,
    kind: IconKind,
    text: &str,
    fill: Color32,
    fg: Color32,
) -> egui::Response {
    icon_button_sized(ui, kind, text, fill, fg, 24.0, 12.0, Vec2::new(9.0, 4.0), 6.0)
}

fn icon_button_sized(
    ui: &mut egui::Ui,
    kind: IconKind,
    text: &str,
    fill: Color32,
    fg: Color32,
    height: f32,
    font_size: f32,
    pad: Vec2,
    radius: f32,
) -> egui::Response {
    let font = egui::FontId::proportional(font_size);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, fg);
    let icon_sz = (font_size - 1.0).max(10.0);
    let gap = 5.0_f32;
    let total = Vec2::new(pad.x * 2.0 + icon_sz + gap + galley.size().x, height);
    let (rect, resp) = ui.allocate_exact_size(total, egui::Sense::click());
    let hover_t = ui.ctx().animate_bool_responsive(resp.id, resp.hovered());
    let draw_rect = rect.translate(Vec2::new(0.0, -1.0 * hover_t));
    // Subtle drop shadow under button (grows slightly on hover)
    ui.painter().rect_filled(
        draw_rect.translate(Vec2::new(0.0, 1.5 + hover_t)),
        CornerRadius::same(radius as u8),
        Color32::from_rgba_unmultiplied(24, 34, 48, (18.0 + 12.0 * hover_t) as u8),
    );
    let bg = if hover_t > 0.01 {
        Color32::from_rgb(
            (fill.r() as f32 * (1.0 - 0.05 * hover_t)) as u8,
            (fill.g() as f32 * (1.0 - 0.05 * hover_t)) as u8,
            (fill.b() as f32 * (1.0 - 0.05 * hover_t)) as u8,
        )
    } else {
        fill
    };
    ui.painter().rect_filled(draw_rect, CornerRadius::same(radius as u8), bg);

    let icon_rect = Rect::from_center_size(
        Pos2::new(draw_rect.left() + pad.x + icon_sz * 0.5, draw_rect.center().y),
        Vec2::splat(icon_sz),
    );
    draw_icon(ui.painter(), icon_rect, kind, fg);

    let text_pos = Pos2::new(
        icon_rect.right() + gap,
        draw_rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(text_pos, galley, fg);
    resp
}
