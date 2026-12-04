//! RaTeX in-process: TeX → RaTeX display list (em units) → our draw items (points).
//!
//! No JSON and no bitmap: KaTeX glyphs become ordinary glyph runs drawn by the shell exactly
//! like text, so formulas stay sharp at any zoom and follow the theme colour.

use std::panic::{AssertUnwindSafe, catch_unwind};

use parley::FontContext;
use ratex_layout::{LayoutOptions, layout, to_display_list, validate_layout};
use ratex_types::{Color, DisplayItem, DisplayList, MathStyle, PathCommand};

use crate::fonts::{FontRegistry, MathFonts};
use crate::paint::{GlyphPos, Item, PathOp};

#[derive(Clone, Debug)]
pub struct MathBox {
    pub width: f32,
    /// Height above the baseline.
    pub ascent: f32,
    /// Depth below the baseline.
    pub descent: f32,
    /// Items relative to the box's top-left corner; the baseline is at `y = ascent`.
    pub items: Vec<Item>,
}

fn to_color(c: u32) -> Color {
    let f = |shift: u32| ((c >> shift) & 0xFF) as f32 / 255.0;
    Color::new(f(24), f(16), f(8), f(0))
}

fn from_color(c: &Color) -> u32 {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    (b(c.r) << 24) | (b(c.g) << 16) | (b(c.b) << 8) | b(c.a)
}

fn display_list(tex: &str, display: bool, color: u32) -> Result<DisplayList, String> {
    let tex = tex.to_string();
    catch_unwind(AssertUnwindSafe(move || -> Result<DisplayList, String> {
        let nodes = ratex_parser::parse(&tex).map_err(|e| e.to_string())?;
        let style = if display { MathStyle::Display } else { MathStyle::Text };
        let options = LayoutOptions::default().with_style(style).with_color(to_color(color));
        let lbox = layout(&nodes, &options);
        validate_layout(&lbox)?;
        Ok(to_display_list(&lbox))
    }))
    .unwrap_or_else(|_| Err("RaTeX panicked on this input".into()))
}

/// Whether RaTeX can lay out `tex` (inline when `display` is false); the error message when not.
/// Needs no engine and no fonts.
pub fn check(tex: &str, display: bool) -> Result<(), String> {
    display_list(tex, display, 0x0000_00FF).map(|_| ())
}

pub fn typeset(
    tex: &str,
    display: bool,
    size: f32,
    color: u32,
    reg: &mut FontRegistry,
    mf: &mut MathFonts,
    fcx: &mut FontContext,
    body_family: &str,
) -> Result<MathBox, String> {
    let dl = display_list(tex, display, color)?;
    let s = |v: f64| v as f32 * size;
    let mut items: Vec<Item> = Vec::new();
    for it in &dl.items {
        match it {
            DisplayItem::GlyphPath { x, y, scale, font, char_code, color } => {
                let Some((fid, gid)) = mf.glyph(reg, fcx, font, *char_code, body_family) else { continue };
                let px = *scale as f32 * size;
                let c = from_color(color);
                let g = GlyphPos { id: gid, x: s(*x), y: s(*y) };
                // Merge consecutive glyphs of the same face/size/colour into one run.
                if let Some(Item::Glyphs { font: f, size: sz, color: cc, glyphs, .. }) = items.last_mut() {
                    if *f == fid && *sz == px && *cc == c {
                        glyphs.push(g);
                        continue;
                    }
                }
                items.push(Item::Glyphs { font: fid, size: px, color: c, embolden: false, skew: 0.0, glyphs: vec![g] });
            }
            DisplayItem::Line { x, y, width, thickness, color, dashed } => {
                let t = s(*thickness).max(0.6);
                let (x0, y0, w) = (s(*x), s(*y), s(*width));
                let c = from_color(color);
                if *dashed {
                    let dash = t * 3.0;
                    let mut cx = x0;
                    while cx < x0 + w {
                        let seg = dash.min(x0 + w - cx);
                        items.push(Item::Rect { x: cx, y: y0 - t / 2.0, w: seg, h: t, color: c, radius: 0.0 });
                        cx += dash * 2.0;
                    }
                } else {
                    items.push(Item::Rect { x: x0, y: y0 - t / 2.0, w, h: t, color: c, radius: 0.0 });
                }
            }
            DisplayItem::Rect { x, y, width, height, color } => {
                items.push(Item::Rect { x: s(*x), y: s(*y), w: s(*width), h: s(*height), color: from_color(color), radius: 0.0 });
            }
            DisplayItem::Path { x, y, commands, fill, color } => {
                let (ox, oy) = (s(*x), s(*y));
                let ops = commands
                    .iter()
                    .map(|c| match *c {
                        PathCommand::MoveTo { x, y } => PathOp::Move(ox + s(x), oy + s(y)),
                        PathCommand::LineTo { x, y } => PathOp::Line(ox + s(x), oy + s(y)),
                        PathCommand::QuadTo { x1, y1, x, y } => PathOp::Quad(ox + s(x1), oy + s(y1), ox + s(x), oy + s(y)),
                        PathCommand::CubicTo { x1, y1, x2, y2, x, y } => {
                            PathOp::Cubic(ox + s(x1), oy + s(y1), ox + s(x2), oy + s(y2), ox + s(x), oy + s(y))
                        }
                        PathCommand::Close => PathOp::Close,
                    })
                    .collect();
                items.push(Item::Path { ops, color: from_color(color), fill: *fill, width: (size * 0.04).max(0.6) });
            }
        }
    }
    Ok(MathBox { width: s(dl.width), ascent: s(dl.height), descent: s(dl.depth), items })
}

#[cfg(test)]
mod tests {
    #[test]
    fn check_reports_errors() {
        assert!(super::check("\\frac{a}{b}", false).is_ok());
        assert!(super::check("\\begin{cases} x & y \\\\ z & w \\end{cases}", true).is_ok());
        let e = super::check("\\frac{1}{\\undefinedcommand}", true).unwrap_err();
        assert!(e.contains("undefinedcommand"), "{e}");
        assert!(super::check("x^{", false).is_err());
    }
}
