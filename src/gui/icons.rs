use crate::gui::renderer::{path_bezier, path_close, path_line, path_start, Canvas, PointF, RectF};
use crate::gui::theme::Color;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HugeIcon {
    DashboardSquare,
    SlidersHorizontal,
    Flash,
    Shield,
    Sun,
    Moon,
    MinimizeTray,
    Delete,
    Cancel,
    ExternalOpen,
    PowerOff,
}

pub fn draw_hugeicon(c: &Canvas<'_>, icon: HugeIcon, cx: f32, cy: f32, size: f32, color: Color) {
    let k = size / 24.0;
    let ox = cx - size * 0.5;
    let oy = cy - size * 0.5;
    let sw = (1.6 * k).max(1.25);
    let px = |x: f32| ox + x * k;
    let py = |y: f32| oy + y * k;

    match icon {
        HugeIcon::DashboardSquare => {
            let w = 7.4 * k;
            let rad = 2.0 * k;
            c.stroke_round_rect(RectF::new(px(3.2), py(3.2), w, w), rad, color, sw);
            c.stroke_round_rect(RectF::new(px(13.4), py(3.2), w, w), rad, color, sw);
            c.stroke_round_rect(RectF::new(px(3.2), py(13.4), w, w), rad, color, sw);
            c.stroke_round_rect(RectF::new(px(13.4), py(13.4), w, w), rad, color, sw);
        }

        HugeIcon::SlidersHorizontal => {
            c.draw_line_round(px(3.0), py(6.0), px(8.0), py(6.0), color, sw);
            c.draw_line_round(px(14.0), py(6.0), px(21.0), py(6.0), color, sw);
            c.stroke_circle(px(11.0), py(6.0), 2.5 * k, color, sw);

            c.draw_line_round(px(3.0), py(12.0), px(14.0), py(12.0), color, sw);
            c.draw_line_round(px(20.0), py(12.0), px(21.0), py(12.0), color, sw);
            c.stroke_circle(px(17.0), py(12.0), 2.5 * k, color, sw);

            c.draw_line_round(px(3.0), py(18.0), px(5.0), py(18.0), color, sw);
            c.draw_line_round(px(11.0), py(18.0), px(21.0), py(18.0), color, sw);
            c.stroke_circle(px(8.0), py(18.0), 2.5 * k, color, sw);
        }

        HugeIcon::Flash => {
            c.draw_path_round(color, sw, |path| unsafe {
                path_start(path);
                path_line(path, px(13.2), py(2.8), px(5.2), py(13.2));
                path_line(path, px(5.2), py(13.2), px(11.5), py(13.2));
                path_line(path, px(11.5), py(13.2), px(10.8), py(21.2));
                path_line(path, px(10.8), py(21.2), px(18.8), py(10.8));
                path_line(path, px(18.8), py(10.8), px(12.5), py(10.8));
                path_close(path);
            });
        }

        HugeIcon::Shield => {
            c.draw_path_round(color, sw, |path| unsafe {
                path_start(path);
                path_bezier(path, px(12.0), py(2.8), px(15.5), py(4.8), px(18.5), py(5.2), px(19.5), py(5.5));
                path_bezier(path, px(19.5), py(5.5), px(19.8), py(13.5), px(16.8), py(18.6), px(12.0), py(21.2));
                path_bezier(path, px(12.0), py(21.2), px(7.2), py(18.6), px(4.2), py(13.5), px(4.5), py(5.5));
                path_bezier(path, px(4.5), py(5.5), px(5.5), py(5.2), px(8.5), py(4.8), px(12.0), py(2.8));
                path_close(path);
            });
        }

        HugeIcon::Sun => {
            c.stroke_circle(px(12.0), py(12.0), 4.2 * k, color, sw);
            for i in 0..8 {
                let a = (i as f32) * std::f32::consts::FRAC_PI_4;
                let (sa, ca) = a.sin_cos();
                c.draw_line_round(
                    px(12.0 + ca * 7.2),
                    py(12.0 + sa * 7.2),
                    px(12.0 + ca * 9.5),
                    py(12.0 + sa * 9.5),
                    color,
                    sw,
                );
            }
        }

        HugeIcon::Moon => {
            c.draw_path_round(color, sw, |path| unsafe {
                path_start(path);
                path_bezier(path, px(19.8), py(14.8), px(18.0), py(18.8), px(13.4), py(21.0), px(8.8), py(19.8));
                path_bezier(path, px(8.8), py(19.8), px(4.2), py(18.4), px(2.4), py(13.4), px(4.2), py(8.8));
                path_bezier(path, px(4.2), py(8.8), px(5.5), py(5.6), px(8.4), py(3.8), px(11.4), py(3.6));
                path_bezier(path, px(11.4), py(3.6), px(9.6), py(7.4), px(10.8), py(11.8), px(14.2), py(13.8));
                path_bezier(path, px(14.2), py(13.8), px(16.2), py(15.0), px(18.2), py(15.1), px(19.8), py(14.8));
                path_close(path);
            });
        }

        HugeIcon::MinimizeTray => {
            c.stroke_round_rect(
                RectF::new(px(3.2), py(3.2), 17.6 * k, 17.6 * k),
                4.0 * k,
                color,
                sw,
            );
            c.draw_line_round(px(8.0), py(8.0), px(15.5), py(15.5), color, sw);
            c.draw_line_round(px(15.5), py(10.5), px(15.5), py(15.5), color, sw);
            c.draw_line_round(px(10.5), py(15.5), px(15.5), py(15.5), color, sw);
        }

        HugeIcon::Delete => {
            c.draw_line_round(px(4.5), py(6.5), px(19.5), py(6.5), color, sw);
            c.draw_line_round(px(9.2), py(3.5), px(14.8), py(3.5), color, sw);
            c.draw_path_round(color, sw, |path| unsafe {
                path_start(path);
                path_line(path, px(6.5), py(6.5), px(7.4), py(19.2));
                path_line(path, px(7.4), py(19.2), px(16.6), py(19.2));
                path_line(path, px(16.6), py(19.2), px(17.5), py(6.5));
            });
            c.draw_line_round(px(10.2), py(10.5), px(10.2), py(15.8), color, sw);
            c.draw_line_round(px(13.8), py(10.5), px(13.8), py(15.8), color, sw);
        }

        HugeIcon::Cancel => {
            c.draw_line_round(px(6.5), py(6.5), px(17.5), py(17.5), color, sw);
            c.draw_line_round(px(17.5), py(6.5), px(6.5), py(17.5), color, sw);
        }

        HugeIcon::ExternalOpen => {
            c.draw_polyline(
                &[
                    PointF { x: px(11.0), y: py(5.0) },
                    PointF { x: px(5.5), y: py(5.0) },
                    PointF { x: px(5.5), y: py(18.5) },
                    PointF { x: px(19.0), y: py(18.5) },
                    PointF { x: px(19.0), y: py(13.0) },
                ],
                color,
                sw,
            );
            c.draw_line_round(px(11.5), py(12.5), px(19.0), py(5.0), color, sw);
            c.draw_line_round(px(14.0), py(5.0), px(19.0), py(5.0), color, sw);
            c.draw_line_round(px(19.0), py(5.0), px(19.0), py(10.0), color, sw);
        }

        HugeIcon::PowerOff => {
            c.draw_arc_round(
                RectF::new(px(4.5), py(5.0), 15.0 * k, 15.0 * k),
                -52.0,
                284.0,
                color,
                sw,
            );
            c.draw_line_round(px(12.0), py(3.0), px(12.0), py(11.5), color, sw);
        }
    }
}
