use crate::{geometry::Rect, theme::Rgba};
use tiny_skia::{FillRule, Mask, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform};

pub struct Canvas<'a> {
    pub image: &'a mut Pixmap,
    pub scale: f32,
    pub mask: Option<Mask>,
}

fn rounded(r: Rect, radius: f32) -> Option<Path> {
    if r.w <= 0.0 || r.h <= 0.0 {
        return None;
    }
    let d = radius.min(r.w / 2.).min(r.h / 2.);
    let (x, y, u, v) = (r.x, r.y, r.right(), r.bottom());
    let mut p = PathBuilder::new();
    p.move_to(x + d, y);
    p.line_to(u - d, y);
    p.quad_to(u, y, u, y + d);
    p.line_to(u, v - d);
    p.quad_to(u, v, u - d, v);
    p.line_to(x + d, v);
    p.quad_to(x, v, x, v - d);
    p.line_to(x, y + d);
    p.quad_to(x, y, x + d, y);
    p.close();
    p.finish()
}

impl Canvas<'_> {
    pub fn transform(&self) -> Transform {
        Transform::from_scale(self.scale, self.scale)
    }
    pub fn round(&mut self, r: Rect, radius: f32, color: Rgba) {
        if let Some(p) = rounded(r, radius) {
            let mut paint = Paint::default();
            paint.set_color(color.to_skia());
            self.image.fill_path(
                &p,
                &paint,
                FillRule::Winding,
                self.transform(),
                self.mask.as_ref(),
            );
        }
    }
    pub fn round_stroke(&mut self, r: Rect, radius: f32, width: f32, color: Rgba) {
        let half = width / 2.;
        if let Some(p) = rounded(r.inset(half, half), (radius - half).max(0.)) {
            let mut paint = Paint::default();
            paint.set_color(color.to_skia());
            let stroke = Stroke {
                width,
                ..Default::default()
            };
            self.image
                .stroke_path(&p, &paint, &stroke, self.transform(), self.mask.as_ref());
        }
    }
    pub fn shadow(&mut self, r: Rect, radius: f32, c: Rgba) {
        for step in (1..=10).rev() {
            let d = step as f32;
            let mut box_ = r.inset(-d, -d);
            box_.y += 3.;
            // 本体の内側は直後に塗りつぶすため、影は外周だけに描く
            if let (Some(outer), Some(inner)) = (rounded(box_, radius + d), rounded(r, radius)) {
                let mut ring = PathBuilder::new();
                ring.push_path(&outer);
                ring.push_path(&inner);
                if let Some(path) = ring.finish() {
                    let mut paint = Paint::default();
                    paint.set_color(c.fade((11. - d) / 70.).to_skia());
                    self.image
                        .fill_path(&path, &paint, FillRule::EvenOdd, self.transform(), None);
                }
            }
        }
    }
    pub fn clip(&self, r: Rect, radius: f32) -> Option<Mask> {
        let mut m = Mask::new(self.image.width(), self.image.height())?;
        m.fill_path(
            &rounded(r, radius)?,
            FillRule::Winding,
            true,
            self.transform(),
        );
        Some(m)
    }
    pub fn thumbnail(&mut self, r: Rect, p: &Pixmap) {
        if let Some(mut m) = self.clip(r, 6.) {
            if let Some(view) = &self.mask {
                for (a, b) in m.data_mut().iter_mut().zip(view.data()) {
                    *a = (*a).min(*b);
                }
            }
            let t = Transform::from_row(
                r.w * self.scale / p.width() as f32,
                0.,
                0.,
                r.h * self.scale / p.height() as f32,
                r.x * self.scale,
                r.y * self.scale,
            );
            self.image
                .draw_pixmap(0, 0, p.as_ref(), &PixmapPaint::default(), t, Some(&m));
        }
    }
}
