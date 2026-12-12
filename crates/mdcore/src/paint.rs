//! Draw commands. Layout produces `Item`s in block-local coordinates; `PaintBuffer` flattens the
//! visible ones into plain C arrays the shell reads without any decoding.

#[derive(Clone, Copy, Debug)]
pub struct GlyphPos {
    pub id: u16,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug)]
pub enum PathOp {
    Move(f32, f32),
    Line(f32, f32),
    Quad(f32, f32, f32, f32),
    Cubic(f32, f32, f32, f32, f32, f32),
    Close,
}

#[derive(Clone, Debug)]
pub enum Item {
    /// Glyph positions are absolute (baseline points) in the same space as the other items.
    Glyphs { font: u32, size: f32, color: u32, embolden: bool, skew: f32, glyphs: Vec<GlyphPos> },
    Rect { x: f32, y: f32, w: f32, h: f32, color: u32, radius: f32 },
    StrokeRect { x: f32, y: f32, w: f32, h: f32, color: u32, radius: f32, width: f32 },
    Line { x0: f32, y0: f32, x1: f32, y1: f32, color: u32, width: f32 },
    Path { ops: Vec<PathOp>, color: u32, fill: bool, width: f32 },
    /// A picture the host loaded for image source `id` (see `image.rs`), stretched to the rect.
    Image { id: u32, x: f32, y: f32, w: f32, h: f32 },
    /// The rectangle of custom block `id` (see `custom.rs`): the host draws it or places a view.
    Custom { id: u32, x: f32, y: f32, w: f32, h: f32 },
    /// A square in front of a link where the host draws its own icon for the link's address `id`
    /// (linkinfo.rs), in colour `color` (the link's).
    Icon { id: u32, x: f32, y: f32, w: f32, h: f32, color: u32 },
    /// What follows up to the matching `Unclip` is drawn only inside this rectangle (a table
    /// wider than the text column, scrolled sideways).
    Clip { x: f32, y: f32, w: f32, h: f32 },
    Unclip,
}

impl Item {
    pub fn translated(&self, dx: f32, dy: f32) -> Item {
        match self {
            Item::Glyphs { font, size, color, embolden, skew, glyphs } => Item::Glyphs {
                font: *font,
                size: *size,
                color: *color,
                embolden: *embolden,
                skew: *skew,
                glyphs: glyphs.iter().map(|g| GlyphPos { id: g.id, x: g.x + dx, y: g.y + dy }).collect(),
            },
            Item::Rect { x, y, w, h, color, radius } => {
                Item::Rect { x: x + dx, y: y + dy, w: *w, h: *h, color: *color, radius: *radius }
            }
            Item::StrokeRect { x, y, w, h, color, radius, width } => Item::StrokeRect {
                x: x + dx,
                y: y + dy,
                w: *w,
                h: *h,
                color: *color,
                radius: *radius,
                width: *width,
            },
            Item::Line { x0, y0, x1, y1, color, width } => Item::Line {
                x0: x0 + dx,
                y0: y0 + dy,
                x1: x1 + dx,
                y1: y1 + dy,
                color: *color,
                width: *width,
            },
            Item::Path { ops, color, fill, width } => Item::Path {
                ops: ops.iter().map(|op| op.translated(dx, dy)).collect(),
                color: *color,
                fill: *fill,
                width: *width,
            },
            Item::Image { id, x, y, w, h } => Item::Image { id: *id, x: x + dx, y: y + dy, w: *w, h: *h },
            Item::Custom { id, x, y, w, h } => Item::Custom { id: *id, x: x + dx, y: y + dy, w: *w, h: *h },
            Item::Icon { id, x, y, w, h, color } => Item::Icon { id: *id, x: x + dx, y: y + dy, w: *w, h: *h, color: *color },
            Item::Clip { x, y, w, h } => Item::Clip { x: x + dx, y: y + dy, w: *w, h: *h },
            Item::Unclip => Item::Unclip,
        }
    }
}

impl PathOp {
    pub fn to_c(self) -> MdPathOp {
        match self {
            PathOp::Move(x, y) => MdPathOp { op: PATH_MOVE, x, y, ..Default::default() },
            PathOp::Line(x, y) => MdPathOp { op: PATH_LINE, x, y, ..Default::default() },
            PathOp::Quad(x1, y1, x, y) => MdPathOp { op: PATH_QUAD, x, y, x1, y1, ..Default::default() },
            PathOp::Cubic(x1, y1, x2, y2, x, y) => MdPathOp { op: PATH_CUBIC, x, y, x1, y1, x2, y2 },
            PathOp::Close => MdPathOp { op: PATH_CLOSE, ..Default::default() },
        }
    }

    pub fn translated(&self, dx: f32, dy: f32) -> PathOp {
        match *self {
            PathOp::Move(x, y) => PathOp::Move(x + dx, y + dy),
            PathOp::Line(x, y) => PathOp::Line(x + dx, y + dy),
            PathOp::Quad(x1, y1, x, y) => PathOp::Quad(x1 + dx, y1 + dy, x + dx, y + dy),
            PathOp::Cubic(x1, y1, x2, y2, x, y) => PathOp::Cubic(x1 + dx, y1 + dy, x2 + dx, y2 + dy, x + dx, y + dy),
            PathOp::Close => PathOp::Close,
        }
    }
}

pub const CMD_GLYPHS: u32 = 1;
pub const CMD_FILL_RECT: u32 = 2;
pub const CMD_STROKE_RECT: u32 = 3;
pub const CMD_LINE: u32 = 4;
pub const CMD_FILL_PATH: u32 = 5;
pub const CMD_STROKE_PATH: u32 = 6;
pub const CMD_IMAGE: u32 = 7;
pub const CMD_CUSTOM: u32 = 8;
pub const CMD_CLIP: u32 = 9;
pub const CMD_UNCLIP: u32 = 10;
pub const CMD_ICON: u32 = 11;

pub const PATH_MOVE: u32 = 0;
pub const PATH_LINE: u32 = 1;
pub const PATH_QUAD: u32 = 2;
pub const PATH_CUBIC: u32 = 3;
pub const PATH_CLOSE: u32 = 4;

/// One draw command. Field use depends on `kind` (see `include/mdcore.h`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct MdCmd {
    pub kind: u32,
    pub color: u32,
    pub font: u32,
    pub start: u32,
    pub count: u32,
    pub flags: u32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub size: f32,
    pub radius: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct MdPathOp {
    pub op: u32,
    pub x: f32,
    pub y: f32,
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

#[derive(Default)]
pub struct PaintBuffer {
    pub cmds: Vec<MdCmd>,
    pub glyph_ids: Vec<u16>,
    /// x0, y0, x1, y1, … (absolute, baseline points)
    pub glyph_pos: Vec<f32>,
    pub path_ops: Vec<MdPathOp>,
}

impl PaintBuffer {
    pub fn clear(&mut self) {
        self.cmds.clear();
        self.glyph_ids.clear();
        self.glyph_pos.clear();
        self.path_ops.clear();
    }

    pub fn push(&mut self, item: &Item, dx: f32, dy: f32) {
        let mut cmd = MdCmd::default();
        match item {
            Item::Glyphs { font, size, color, embolden, skew, glyphs } => {
                cmd.kind = CMD_GLYPHS;
                cmd.start = self.glyph_ids.len() as u32;
                cmd.count = glyphs.len() as u32;
                for g in glyphs {
                    self.glyph_ids.push(g.id);
                    self.glyph_pos.push(g.x + dx);
                    self.glyph_pos.push(g.y + dy);
                }
                cmd.font = *font;
                cmd.size = *size;
                cmd.color = *color;
                cmd.flags = u32::from(*embolden);
                cmd.radius = *skew;
            }
            Item::Rect { x, y, w, h, color, radius } => {
                cmd.kind = CMD_FILL_RECT;
                (cmd.x, cmd.y, cmd.w, cmd.h, cmd.color, cmd.radius) = (x + dx, y + dy, *w, *h, *color, *radius);
            }
            Item::StrokeRect { x, y, w, h, color, radius, width } => {
                cmd.kind = CMD_STROKE_RECT;
                (cmd.x, cmd.y, cmd.w, cmd.h, cmd.color, cmd.radius, cmd.size) =
                    (x + dx, y + dy, *w, *h, *color, *radius, *width);
            }
            Item::Line { x0, y0, x1, y1, color, width } => {
                cmd.kind = CMD_LINE;
                (cmd.x, cmd.y, cmd.w, cmd.h, cmd.color, cmd.size) = (x0 + dx, y0 + dy, x1 + dx, y1 + dy, *color, *width);
            }
            Item::Path { ops, color, fill, width } => {
                cmd.kind = if *fill { CMD_FILL_PATH } else { CMD_STROKE_PATH };
                cmd.start = self.path_ops.len() as u32;
                cmd.count = ops.len() as u32;
                cmd.color = *color;
                cmd.size = *width;
                for op in ops {
                    self.path_ops.push(op.translated(dx, dy).to_c());
                }
            }
            Item::Image { id, x, y, w, h } => {
                cmd.kind = CMD_IMAGE;
                (cmd.font, cmd.x, cmd.y, cmd.w, cmd.h) = (*id, x + dx, y + dy, *w, *h);
            }
            Item::Custom { id, x, y, w, h } => {
                cmd.kind = CMD_CUSTOM;
                (cmd.font, cmd.x, cmd.y, cmd.w, cmd.h) = (*id, x + dx, y + dy, *w, *h);
            }
            Item::Icon { id, x, y, w, h, color } => {
                cmd.kind = CMD_ICON;
                (cmd.font, cmd.x, cmd.y, cmd.w, cmd.h, cmd.color) = (*id, x + dx, y + dy, *w, *h, *color);
            }
            Item::Clip { x, y, w, h } => {
                cmd.kind = CMD_CLIP;
                (cmd.x, cmd.y, cmd.w, cmd.h) = (x + dx, y + dy, *w, *h);
            }
            Item::Unclip => cmd.kind = CMD_UNCLIP,
        }
        self.cmds.push(cmd);
    }
}
