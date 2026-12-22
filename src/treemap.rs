use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Vec2};

#[derive(Clone, Debug)]
pub struct TreemapItem {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub count: u64,
    pub dir: bool,
}

#[derive(Clone, Debug)]
pub struct TreemapTile {
    pub item: TreemapItem,
    pub rect: Rect,
    pub color_idx: usize,
}

pub const PALETTE: [(Color32, Color32); 6] = [
    // Terracotta
    (Color32::from_rgb(211, 148, 125), Color32::from_rgb(169, 101, 83)),
    // Sage / Teal
    (Color32::from_rgb(140, 185, 173), Color32::from_rgb(87, 136, 126)),
    // Slate Blue
    (Color32::from_rgb(154, 182, 206), Color32::from_rgb(96, 127, 154)),
    // Lavender
    (Color32::from_rgb(177, 154, 195), Color32::from_rgb(129, 107, 150)),
    // Warm Ochre
    (Color32::from_rgb(200, 179, 134), Color32::from_rgb(150, 128, 85)),
    // Cool Gray
    (Color32::from_rgb(158, 175, 180), Color32::from_rgb(111, 129, 136)),
];

pub fn layout_treemap(items: &[TreemapItem], bounds: Rect, gap: f32) -> Vec<TreemapTile> {
    let mut non_zero: Vec<(usize, TreemapItem)> = items
        .iter()
        .filter(|i| i.size > 0)
        .cloned()
        .enumerate()
        .collect();
    if non_zero.is_empty() || bounds.width() < 8.0 || bounds.height() < 8.0 {
        return Vec::new();
    }
    non_zero.sort_by(|a, b| b.1.size.cmp(&a.1.size));

    let total: f64 = non_zero.iter().map(|(_, i)| i.size as f64).sum();
    if total <= 0.0 {
        return Vec::new();
    }

    let mut out = Vec::with_capacity(non_zero.len());
    squarify(&non_zero, bounds, total, gap, &mut out);
    out
}

fn squarify(
    items: &[(usize, TreemapItem)],
    rect: Rect,
    total_size: f64,
    gap: f32,
    out: &mut Vec<TreemapTile>,
) {
    if items.is_empty() || rect.width() < 2.0 || rect.height() < 2.0 || total_size <= 0.0 {
        return;
    }
    if items.len() == 1 {
        let (idx, item) = &items[0];
        let inset = gap * 0.5;
        let r = rect.shrink(inset);
        if r.width() >= 2.0 && r.height() >= 2.0 {
            out.push(TreemapTile {
                item: item.clone(),
                rect: r,
                color_idx: *idx % PALETTE.len(),
            });
        }
        return;
    }

    let w = rect.width() as f64;
    let h = rect.height() as f64;
    let area = w * h;
    let short_side = w.min(h);

    let mut row_end = 1usize;
    let mut best_worst = worst_aspect(&items[..1], total_size, area, short_side);

    for i in 2..=items.len() {
        let candidate = worst_aspect(&items[..i], total_size, area, short_side);
        if candidate <= best_worst {
            best_worst = candidate;
            row_end = i;
        } else {
            break;
        }
    }

    let row = &items[..row_end];
    let rest = &items[row_end..];
    let row_sum: f64 = row.iter().map(|(_, it)| it.size as f64).sum();
    let frac = (row_sum / total_size).clamp(0.0, 1.0);

    let (row_rect, rest_rect) = if w >= h {
        let split_x = rect.left() + (rect.width() as f64 * frac) as f32;
        (
            Rect::from_min_max(rect.min, Pos2::new(split_x, rect.max.y)),
            Rect::from_min_max(Pos2::new(split_x, rect.min.y), rect.max),
        )
    } else {
        let split_y = rect.top() + (rect.height() as f64 * frac) as f32;
        (
            Rect::from_min_max(rect.min, Pos2::new(rect.max.x, split_y)),
            Rect::from_min_max(Pos2::new(rect.min.x, split_y), rect.max),
        )
    };

    // Place row items along the row_rect
    let mut cursor = if w >= h { row_rect.top() } else { row_rect.left() };
    for (idx, item) in row {
        let item_frac = if row_sum > 0.0 {
            item.size as f64 / row_sum
        } else {
            0.0
        };
        let r = if w >= h {
            let h_px = (row_rect.height() as f64 * item_frac) as f32;
            let r = Rect::from_min_size(Pos2::new(row_rect.left(), cursor), Vec2::new(row_rect.width(), h_px));
            cursor += h_px;
            r
        } else {
            let w_px = (row_rect.width() as f64 * item_frac) as f32;
            let r = Rect::from_min_size(Pos2::new(cursor, row_rect.top()), Vec2::new(w_px, row_rect.height()));
            cursor += w_px;
            r
        };
        let r = r.shrink(gap * 0.5);
        if r.width() >= 2.0 && r.height() >= 2.0 {
            out.push(TreemapTile {
                item: item.clone(),
                rect: r,
                color_idx: *idx % PALETTE.len(),
            });
        }
    }

    squarify(rest, rest_rect, total_size - row_sum, gap, out);
}

fn worst_aspect(
    row: &[(usize, TreemapItem)],
    total_size: f64,
    total_area: f64,
    short_side: f64,
) -> f64 {
    if row.is_empty() || short_side <= 0.0 || total_size <= 0.0 {
        return f64::MAX;
    }
    let row_sum: f64 = row.iter().map(|(_, it)| it.size as f64).sum();
    let row_area = total_area * (row_sum / total_size);
    if row_area <= 0.0 {
        return f64::MAX;
    }
    let s2 = short_side * short_side;
    let mut worst = 0.0_f64;
    for (_, it) in row {
        let a = total_area * (it.size as f64 / total_size);
        if a <= 0.0 {
            continue;
        }
        let r1 = (s2 * a) / (row_area * row_area);
        let r2 = (row_area * row_area) / (s2 * a);
        worst = worst.max(r1.max(r2));
    }
    worst
}

pub fn draw_tile(
    painter: &egui::Painter,
    tile: &TreemapTile,
    is_focused: bool,
    hover_t: f32,
    show_labels: bool,
    _total_parent_size: u64,
) {
    let (top_col, bot_col) = PALETTE[tile.color_idx];
    let rect = tile.rect.translate(Vec2::new(0.0, -1.5 * hover_t));
    let radius = CornerRadius::same(6);

    // Soft drop shadow underneath tile
    let shadow_rect = tile.rect.translate(Vec2::new(0.0, 3.0 + hover_t * 2.0));
    painter.rect_filled(
        shadow_rect,
        radius,
        Color32::from_rgba_unmultiplied(24, 34, 48, (24.0 + 18.0 * hover_t) as u8),
    );

    // Smooth vertical gradient inside a 6px rounded rectangle using a single Mesh
    draw_rounded_gradient_rect(painter, rect, 6.0, top_col, bot_col);

    if hover_t > 0.01 {
        painter.rect_filled(rect, radius, Color32::from_white_alpha((28.0 * hover_t) as u8));
    }
    if is_focused {
        painter.rect_stroke(
            rect,
            radius,
            egui::Stroke::new(2.0_f32, Color32::from_rgb(255, 255, 255)),
            egui::StrokeKind::Inside,
        );
    }

    // Only draw labels if tile is large enough
    if show_labels && rect.width() >= 64.0 && rect.height() >= 36.0 {
        let clipped = painter.with_clip_rect(rect.shrink(6.0));
        clipped.text(
            rect.min + Vec2::new(10.0, 9.0),
            egui::Align2::LEFT_TOP,
            &tile.item.name,
            egui::FontId::proportional(13.0),
            Color32::WHITE,
        );
        if rect.height() >= 50.0 {
            let sub = crate::model::format_bytes(tile.item.size);
            clipped.text(
                rect.min + Vec2::new(10.0, 28.0),
                egui::Align2::LEFT_TOP,
                sub,
                egui::FontId::proportional(11.0),
                Color32::from_white_alpha(225),
            );
        }
    }
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgb(
        (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t) as u8,
        (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t) as u8,
        (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t) as u8,
    )
}

pub fn build_rounded_gradient_shape(
    rect: Rect,
    r: f32,
    top_col: Color32,
    bot_col: Color32,
) -> egui::Shape {
    let r = r.min(rect.width() * 0.5).min(rect.height() * 0.5);
    let mut mesh = egui::Mesh::default();
    let center = rect.center();
    let center_col = lerp_color(top_col, bot_col, 0.5);
    mesh.vertices.push(egui::epaint::Vertex {
        pos: center,
        uv: egui::epaint::WHITE_UV,
        color: center_col,
    });

    let steps = 4usize;
    let corners = [
        (Pos2::new(rect.max.x - r, rect.min.y + r), -std::f32::consts::FRAC_PI_2, 0.0),
        (Pos2::new(rect.max.x - r, rect.max.y - r), 0.0, std::f32::consts::FRAC_PI_2),
        (Pos2::new(rect.min.x + r, rect.max.y - r), std::f32::consts::FRAC_PI_2, std::f32::consts::PI),
        (Pos2::new(rect.min.x + r, rect.min.y + r), std::f32::consts::PI, 1.5 * std::f32::consts::PI),
    ];

    let h = rect.height().max(1.0);
    for (c, a0, a1) in corners {
        for s in 0..=steps {
            let a = a0 + (a1 - a0) * (s as f32 / steps as f32);
            let p = Pos2::new(c.x + r * a.cos(), c.y + r * a.sin());
            let t = (p.y - rect.min.y) / h;
            mesh.vertices.push(egui::epaint::Vertex {
                pos: p,
                uv: egui::epaint::WHITE_UV,
                color: lerp_color(top_col, bot_col, t),
            });
        }
    }

    let ring_len = (mesh.vertices.len() - 1) as u32;
    for i in 0..ring_len {
        let next = if i + 1 == ring_len { 1 } else { i + 2 };
        mesh.add_triangle(0, i + 1, next);
    }
    egui::Shape::mesh(mesh)
}

pub fn draw_rounded_gradient_rect(
    painter: &egui::Painter,
    rect: Rect,
    r: f32,
    top_col: Color32,
    bot_col: Color32,
) {
    painter.add(build_rounded_gradient_shape(rect, r, top_col, bot_col));
}
