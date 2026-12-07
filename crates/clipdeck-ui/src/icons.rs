use crate::{geometry::Rect, paint::Canvas, theme::Rgba};
use std::f32::consts::FRAC_1_SQRT_2;
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, Stroke, Transform};

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    History,
    Pin,
    Pinned,
    Emoji,
    Face,
    Symbol,
    Search,
    Clear,
    Pause,
    Resume,
    ClearAll,
    Link,
    File,
    Plain,
    Trash,
    Settings,
    Back,
    Plus,
    Minus,
}

/// 中心 `(10, 10)` の 45 度回転座標 `(u, v)` をアイコン座標 `(x, y)` へ変換する
/// `u` は右上方向、`v` は右下方向
fn rot45(u: f32, v: f32) -> (f32, f32) {
    (
        10.0 + (u + v) * FRAC_1_SQRT_2,
        10.0 + (-u + v) * FRAC_1_SQRT_2,
    )
}

/// `rot45` 座標系で 180 度半円弧（2 つの 90 度三次ベジェ）を追加する
fn push_link_half(p: &mut PathBuilder, sign: f32, u_end: f32, u_center: f32, r: f32) {
    const K: f32 = 0.552_284_8;
    let s = sign;
    let (x0, y0) = rot45(s * u_end, -s * r);
    let (x1, y1) = rot45(s * u_center, -s * r);
    let (c1x, c1y) = rot45(s * (u_center + K * r), -s * r);
    let (c2x, c2y) = rot45(s * (u_center + r), -s * K * r);
    let (xm, ym) = rot45(s * (u_center + r), 0.0);
    let (c3x, c3y) = rot45(s * (u_center + r), s * K * r);
    let (c4x, c4y) = rot45(s * (u_center + K * r), s * r);
    let (x2, y2) = rot45(s * u_center, s * r);
    let (x3, y3) = rot45(s * u_end, s * r);
    p.move_to(x0, y0);
    p.line_to(x1, y1);
    p.cubic_to(c1x, c1y, c2x, c2y, xm, ym);
    p.cubic_to(c3x, c3y, c4x, c4y, x2, y2);
    p.line_to(x3, y3);
}

pub fn draw(c: &mut Canvas<'_>, icon: Icon, r: Rect, color: Rgba) {
    use Icon::*;
    let mut p = PathBuilder::new();
    let mut fill = PathBuilder::new();
    let paths: &[&[(f32, f32)]] = match icon {
        History => {
            p.push_circle(10., 10., 7.5);
            &[&[(10., 5.5), (10., 10.), (13.8, 12.)]]
        }
        Pin | Pinned => {
            let body = [
                rot45(6.4, -2.5),
                rot45(6.4, 2.5),
                rot45(4.8, 1.8),
                rot45(1.6, 2.1),
                rot45(-0.2, 4.1),
                rot45(-0.2, -4.1),
                rot45(1.6, -2.1),
                rot45(4.8, -1.8),
            ];
            for pb in [&mut p, &mut fill] {
                pb.move_to(body[0].0, body[0].1);
                for &(x, y) in &body[1..] {
                    pb.line_to(x, y);
                }
                pb.close();
            }
            let (nx0, ny0) = rot45(-0.2, 0.0);
            let (nx1, ny1) = rot45(-7.4, 0.0);
            p.move_to(nx0, ny0);
            p.line_to(nx1, ny1);
            &[]
        }
        Emoji => {
            p.push_circle(10., 10., 7.5);
            p.move_to(6.6, 12.0);
            p.quad_to(10., 16.0, 13.4, 12.0);
            &[&[(7.3, 8.2), (7.3, 8.25)], &[(12.7, 8.2), (12.7, 8.25)]]
        }
        Face => {
            p.move_to(4.2, 4.2);
            p.quad_to(1.4, 10., 4.2, 15.8);
            p.move_to(15.8, 4.2);
            p.quad_to(18.6, 10., 15.8, 15.8);
            &[
                &[(5.6, 9.2), (7.1, 7.2), (8.6, 9.2)],
                &[(11.4, 9.2), (12.9, 7.2), (14.4, 9.2)],
                &[(8.4, 13.2), (11.6, 13.2)],
            ]
        }
        Symbol => &[&[(15., 4.), (5., 4.), (11., 10.), (5., 16.), (15., 16.)]],
        Search => {
            p.push_circle(8.5, 8.5, 5.5);
            &[&[(12.5, 12.5), (17., 17.)]]
        }
        Clear => &[&[(5., 5.), (15., 15.)], &[(15., 5.), (5., 15.)]],
        Pause => &[&[(7., 4.), (7., 16.)], &[(13., 4.), (13., 16.)]],
        Resume => {
            p.move_to(6., 3.5);
            p.line_to(16., 10.);
            p.line_to(6., 16.5);
            p.close();
            &[]
        }
        Trash => &[
            &[(3.8, 6.), (16.2, 6.)],
            &[(7.5, 6.), (8., 3.5), (12., 3.5), (12.5, 6.)],
            &[(5.2, 6.), (6.1, 16.5), (13.9, 16.5), (14.8, 6.)],
            &[(8.5, 9.2), (8.7, 13.6)],
            &[(11.5, 9.2), (11.3, 13.6)],
        ],
        ClearAll => &[
            &[(3.8, 6.), (16.2, 6.)],
            &[(7.5, 6.), (8., 3.5), (12., 3.5), (12.5, 6.)],
            &[(5.2, 6.), (6.1, 16.5), (13.9, 16.5), (14.8, 6.)],
            &[(8.3, 9.5), (11.7, 12.9)],
            &[(11.7, 9.5), (8.3, 12.9)],
        ],
        Link => {
            push_link_half(&mut p, 1.0, 1.45, 4.3, 3.2);
            push_link_half(&mut p, -1.0, 1.45, 4.3, 3.2);
            let (bx0, by0) = rot45(-2.8, 0.0);
            let (bx1, by1) = rot45(2.8, 0.0);
            p.move_to(bx0, by0);
            p.line_to(bx1, by1);
            &[]
        }
        File => {
            p.move_to(4.5, 2.5);
            p.line_to(11., 2.5);
            p.line_to(15.5, 7.);
            p.line_to(15.5, 17.5);
            p.line_to(4.5, 17.5);
            p.close();
            &[&[(11., 2.5), (11., 7.), (15.5, 7.)]]
        }
        Plain => &[
            &[(4., 6.), (4., 4.), (16., 4.), (16., 6.)],
            &[(10., 4.), (10., 16.)],
            &[(7., 16.), (13., 16.)],
        ],
        Settings => {
            p.push_circle(10., 10., 2.6);
            let mut started = false;
            for i in 0..6u8 {
                let base = f32::from(i) * 60.0;
                for (deg, r) in [
                    (base - 11.0, 8.0),
                    (base + 11.0, 8.0),
                    (base + 21.0, 5.4),
                    (base + 39.0, 5.4),
                ] {
                    let (s, c) = deg.to_radians().sin_cos();
                    let (x, y) = (10.0 + r * c, 10.0 + r * s);
                    if !started {
                        p.move_to(x, y);
                        started = true;
                    } else {
                        p.line_to(x, y);
                    }
                }
            }
            p.close();
            &[]
        }
        Back => &[
            &[(16., 10.), (4., 10.)],
            &[(10., 4.), (4., 10.), (10., 16.)],
        ],
        Plus => &[&[(10., 4.), (10., 16.)], &[(4., 10.), (16., 10.)]],
        Minus => &[&[(4., 10.), (16., 10.)]],
    };
    for line in paths {
        if let Some((&(x, y), rest)) = line.split_first() {
            p.move_to(x, y);
            for &(x, y) in rest {
                p.line_to(x, y);
            }
        }
    }
    let mut paint = Paint::default();
    paint.set_color(color.to_skia());
    let s = c.scale;
    let t = Transform::from_row(r.w * s / 20., 0., 0., r.h * s / 20., r.x * s, r.y * s);
    if icon == Pinned
        && let Some(fill_path) = fill.finish()
    {
        c.image
            .fill_path(&fill_path, &paint, FillRule::Winding, t, c.mask.as_ref());
    }
    if let Some(path) = p.finish() {
        let stroke = Stroke {
            width: 1.65,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        c.image
            .stroke_path(&path, &paint, &stroke, t, c.mask.as_ref());
    }
}
