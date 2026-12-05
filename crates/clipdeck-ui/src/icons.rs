use crate::{geometry::Rect, paint::Canvas, theme::Rgba};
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

pub fn draw(c: &mut Canvas<'_>, icon: Icon, r: Rect, color: Rgba) {
    use Icon::*;
    let mut p = PathBuilder::new();
    let paths: &[&[(f32, f32)]] = match icon {
        History => {
            p.push_circle(10., 10., 7.5);
            &[&[(10., 5.), (10., 10.), (14., 12.)]]
        }
        Pin | Pinned => &[
            &[
                (8., 3.),
                (16., 6.),
                (13., 8.),
                (12., 12.),
                (13., 14.),
                (5., 11.),
                (8., 9.),
                (9., 5.),
                (8., 3.),
            ],
            &[(8., 12.), (5., 17.)],
        ],
        Emoji => {
            p.push_circle(10., 10., 7.5);
            p.move_to(6., 11.);
            p.quad_to(10., 18., 14., 11.);
            &[&[(7., 7.), (7., 8.)], &[(13., 7.), (13., 8.)]]
        }
        Face => &[
            &[(4., 4.), (2., 10.), (4., 16.)],
            &[(16., 4.), (18., 10.), (16., 16.)],
            &[(5., 9.), (7., 7.), (8., 9.)],
            &[(12., 9.), (13., 7.), (15., 9.)],
            &[(8., 13.), (12., 13.)],
        ],
        Symbol => &[&[(15., 4.), (5., 4.), (11., 10.), (5., 16.), (15., 16.)]],
        Search => {
            p.push_circle(8., 8., 5.5);
            &[&[(12., 12.), (17., 17.)]]
        }
        Clear => &[&[(5., 5.), (15., 15.)], &[(15., 5.), (5., 15.)]],
        Pause => &[&[(7., 4.), (7., 16.)], &[(13., 4.), (13., 16.)]],
        Resume => &[&[(6., 3.), (16., 10.), (6., 17.), (6., 3.)]],
        Trash | ClearAll => {
            if icon == ClearAll {
                p.move_to(1., 3.);
                p.line_to(5., 3.);
            }
            &[
                &[(4., 6.), (16., 6.)],
                &[(6., 6.), (7., 17.), (13., 17.), (14., 6.)],
                &[(8., 3.), (12., 3.)],
            ]
        }
        Link => &[
            &[
                (8., 7.),
                (11., 4.),
                (15., 4.),
                (17., 6.),
                (17., 9.),
                (13., 13.),
            ],
            &[
                (11., 13.),
                (8., 16.),
                (5., 16.),
                (3., 14.),
                (3., 11.),
                (7., 7.),
            ],
            &[(7., 12.), (12., 7.)],
        ],
        File => &[
            &[
                (5., 2.),
                (11., 2.),
                (16., 7.),
                (16., 17.),
                (5., 17.),
                (5., 2.),
            ],
            &[(11., 2.), (11., 7.), (16., 7.)],
        ],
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
        Back => &[&[(16., 10.), (4., 10.)], &[(10., 4.), (4., 10.), (10., 16.)]],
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
    if let Some(path) = p.finish() {
        let mut paint = Paint::default();
        paint.set_color(color.to_skia());
        let s = c.scale;
        let t = Transform::from_row(r.w * s / 20., 0., 0., r.h * s / 20., r.x * s, r.y * s);
        if icon == Pinned {
            c.image
                .fill_path(&path, &paint, FillRule::Winding, t, c.mask.as_ref());
        }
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
