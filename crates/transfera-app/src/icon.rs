//! Procedurally rendered application icon (no binary asset needed).
//!
//! A rounded tile with a blue→violet gradient and two opposing white arrows.

/// Renders the icon as RGBA pixels.
pub fn render(size: u32) -> Vec<u8> {
    let s = size as f32;
    let mut px = vec![0u8; (size * size * 4) as usize];
    let radius = s * 0.23;
    let top = [0x6E as f32, 0x8B as f32, 0xFF as f32];
    let bottom = [0x9B as f32, 0x6B as f32, 0xFF as f32];

    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            // Signed distance to a rounded square (anti-aliased edge).
            let qx = (fx - s / 2.0).abs() - (s / 2.0 - radius);
            let qy = (fy - s / 2.0).abs() - (s / 2.0 - radius);
            let outside =
                (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - radius;
            let alpha = (0.5 - outside).clamp(0.0, 1.0);
            if alpha <= 0.0 {
                continue;
            }
            let t = fy / s;
            let mut c = [
                top[0] + (bottom[0] - top[0]) * t,
                top[1] + (bottom[1] - top[1]) * t,
                top[2] + (bottom[2] - top[2]) * t,
            ];
            let white = arrows_coverage(fx / s, fy / s, 1.0 / s);
            for ch in &mut c {
                *ch = *ch + (255.0 - *ch) * white;
            }
            let i = ((y * size + x) * 4) as usize;
            px[i] = c[0] as u8;
            px[i + 1] = c[1] as u8;
            px[i + 2] = c[2] as u8;
            px[i + 3] = (alpha * 255.0) as u8;
        }
    }
    px
}

/// Coverage (0..1) of the two arrows at normalised coordinates.
fn arrows_coverage(x: f32, y: f32, aa: f32) -> f32 {
    let thickness = 0.065;
    // Upper arrow pointing right, lower arrow pointing left.
    let a = arrow(x, y, 0.27, 0.73, 0.38, thickness, true);
    let b = arrow(x, y, 0.27, 0.73, 0.62, thickness, false);
    let d = a.min(b);
    (0.5 - d / aa).clamp(0.0, 1.0)
}

/// Distance to an arrow (shaft + two head strokes) between x0..x1 at height `cy`.
fn arrow(x: f32, y: f32, x0: f32, x1: f32, cy: f32, t: f32, right: bool) -> f32 {
    let head = 0.12;
    let shaft = seg(x, y, x0, cy, x1, cy);
    let (tip, back) = if right {
        (x1, x1 - head)
    } else {
        (x0, x0 + head)
    };
    let h1 = seg(x, y, tip, cy, back, cy - head);
    let h2 = seg(x, y, tip, cy, back, cy + head);
    shaft.min(h1).min(h2) - t / 2.0
}

fn seg(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (pax, pay) = (px - ax, py - ay);
    let (bax, bay) = (bx - ax, by - ay);
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay)).clamp(0.0, 1.0);
    ((pax - bax * h).powi(2) + (pay - bay * h).powi(2)).sqrt()
}

pub fn icon_data() -> egui::IconData {
    let size = 256;
    egui::IconData {
        rgba: render(size),
        width: size,
        height: size,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn renders_opaque_center_and_transparent_corner() {
        let px = super::render(64);
        let at = |x: usize, y: usize| px[(y * 64 + x) * 4 + 3];
        assert_eq!(at(0, 0), 0);
        assert_eq!(at(32, 32), 255);
    }
}
