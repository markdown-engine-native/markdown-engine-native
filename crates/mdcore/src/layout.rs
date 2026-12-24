//! The engine: document → blocks → laid-out items, plus the geometry editing needs.
//!
//! - Paragraph cache: a shaped parley `Layout` per (display text, style runs, style). A width
//!   change only re-breaks lines; it never reshapes.
//! - Block cache: a top-level block's layout per (source text, width, theme, reveal state).
//!   Unchanged blocks cost a hash lookup; only the block holding the caret depends on it.
//!
//! Every paragraph placed on screen keeps a map from its display text back to the source
//! (`MapRun`s), so a point can be turned into a source offset and back. Markers of the construct
//! under the caret are shown ("revealed"); elsewhere they take no space at all.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use crate::fasthash::{FastBuild, FastHasher};
use std::ops::Range;
use std::sync::Arc;
use crate::clock::Instant;

use parley::setting::Tag;
use parley::{
    Affinity, Alignment, AlignmentOptions, BaseDirection, ContentWidths, Cursor, FontContext, FontFamily, FontFeature,
    FontFeatures, FontStyle, FontVariation, FontVariations, FontWeight, InlineBox, InlineBoxKind, Layout,
    LayoutContext, LineHeight, PositionedLayoutItem, Selection, StyleProperty, VerticalAlign,
};

use crate::edit::EditState;
use crate::custom::{CustomFrame, CustomStore, block_source};
use crate::fonts::{FontRegistry, MathFonts};
use crate::image::{ImageState, ImageStore, display_size, placeholder_label};
use crate::math::{MathBox, typeset};
use crate::paint::{GlyphPos, Item, PaintBuffer, PathOp};
use crate::parse::{Align, Block, BlockKind, Cell, DelimKind, Merge, table_spans, Doc, HtmlTag, Inline, InlineKind, Inlines, ListItem, R, Row, parse_document};
use crate::theme::{Theme, with_alpha};

/// Brush carried through parley: text colour + background (inline code, highlight).
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Paint {
    pub color: u32,
    pub bg: u32,
    /// The run ends with a CJK–Latin gap that its background / underline should not cover (the
    /// next character is drawn differently), in points.
    pub gap: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub init_ms: f64,
    pub parse_ms: f64,
    pub layout_ms: f64,
    pub paint_ms: f64,
    pub blocks: u32,
    pub blocks_reused: u32,
    pub paras_shaped: u32,
    pub paras_rebroken: u32,
    pub maths_typeset: u32,
    pub cmds: u32,
    pub glyphs: u32,
    pub chars: u32,
}

/// Display text ↔ source. Identity runs copy source bytes; atomic runs stand for a whole source
/// range (a formula drawn as one box, a line break that skips the next line's prefix).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MapRun {
    pub disp: usize,
    pub src: usize,
    pub dlen: usize,
    pub slen: usize,
    pub atomic: bool,
}

/// A paragraph on screen (block-relative geometry and source offsets).
#[derive(Clone)]
pub struct ParaPlace {
    pub key: u64,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub align: Align,
    pub runs: Vec<MapRun>,
    /// Source range covered, inclusive end.
    pub src: R,
    /// Height of a plain text line of this paragraph (the caret's height on lines made taller
    /// by a picture or a tall formula).
    pub text_h: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TargetKind {
    /// A line the caret can sit on that is not a paragraph (blank line, formula, rule).
    Line,
    /// A task checkbox; `src` is the `[ ]` box.
    Checkbox,
    /// A properties panel button (`properties::button`).
    Button(u32),
    /// The ▸ / ▾ of a `<details>` (details.rs); `src` is the block's start.
    Details,
    /// A hidden content's eye (hide.rs); `src` is the content's start.
    Hide,
    /// The ▸ / ▾ of a foldable callout, or in a reader its title line (callout.rs); `src` is the
    /// callout's start.
    Callout,
    /// A table cell's whole area (its row's height, or its rows' when merged, × its columns'
    /// width); `src` is its content. A press there puts the caret in that cell.
    Cell,
}

#[derive(Clone)]
pub struct Target {
    pub src: R,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub kind: TargetKind,
}

pub struct LaidBlock {
    pub height: f32,
    pub items: Vec<Item>,
    pub paras: Vec<u64>,
    pub places: Vec<ParaPlace>,
    pub targets: Vec<Target>,
    /// Images shown, and the hash of their states when laid out (stale once a size arrives).
    pub images: Vec<u32>,
    pub image_sig: u64,
    /// Custom blocks shown (same idea), and where (block-relative, source relative to the block).
    pub customs: Vec<u32>,
    pub custom_sig: u64,
    pub frames: Vec<CustomFrame>,
    /// `[[…]]` targets shown (same idea: stale once the host answers).
    pub wikis: Vec<u32>,
    pub wiki_sig: u64,
    /// Ordinary links' addresses the host was asked about (same idea).
    pub link_infos: Vec<u32>,
    pub link_info_sig: u64,
    /// Notes embedded (`![[note]]`), and where their boxes are.
    pub embeds: Vec<u32>,
    pub embed_sig: u64,
    pub embed_boxes: Vec<crate::embed::EmbedBox>,
    /// Tables wider than the column (see hscroll.rs), in the order of their `Item::Clip`s.
    pub scrolls: Vec<HScroll>,
    /// Links in embedded notes and HTML blocks (text that is not the document's own).
    pub links: Vec<crate::links::HotLink>,
    /// That text itself, laid out (it can be selected: aside.rs).
    pub foreign: Vec<crate::aside::Foreign>,
}

/// A table wider than the text column: drawn clipped to the column, scrolled sideways by
/// `offset` (block-relative geometry; `rel` is the table's start relative to the block).
#[derive(Clone, Debug)]
pub struct HScroll {
    pub rel: usize,
    pub x: f32,
    pub y: f32,
    /// The visible width (the column) and the table's height, without the scroll bar under it.
    pub w: f32,
    pub h: f32,
    /// The whole table's width.
    pub content_w: f32,
    pub offset: f32,
    /// A right-to-left table: it starts scrolled to its right end (its first column), and the
    /// offset kept for it counts from there.
    pub rtl: bool,
}

impl HScroll {
    pub fn max_offset(&self) -> f32 {
        (self.content_w - self.w).max(0.0)
    }
}

/// What an inline box shows.
#[derive(Clone)]
pub(crate) enum BoxObj {
    Math(Arc<MathBox>),
    Image(u32),
    /// A link's collapsed `(address)` while editing: a link icon drawn in `color`.
    LinkIcon(u32),
    /// The host's icon for a link's address `id` (linkinfo.rs), in a square at the box's left.
    HostIcon { id: u32, color: u32 },
    /// A checkbox `[ ]` / `[x]` outside a task list (a square of the box's height, centred).
    Checkbox { checked: bool, accent: u32, muted: u32 },
    /// The eye of hidden content (hide.rs), centred in the box: `slash` when the content shows
    /// (click to hide it). `bg` (not 0) fills the box as a pill (hidden content).
    Eye { slash: bool, color: u32, bg: u32 },
    /// A foldable callout's arrow (callout.rs): ▾ open, ▸ folded (◂ right to left).
    Chevron { open: bool, rtl: bool, color: u32 },
}

pub(crate) struct Placed {
    pub y: f32,
    pub src: R,
    pub block: Arc<LaidBlock>,
}

struct ParaEntry {
    layout: Layout<Paint>,
    objs: Vec<BoxObj>,
    used: u64,
    broken: Option<(u32, Align)>,
}

#[derive(Clone, Copy)]
struct ParaStyle {
    size: f32,
    color: u32,
    bold: bool,
    mono: bool,
    line_height: f32,
    align: Align,
    dir: Dir,
}

/// A paragraph's direction (bidi.rs).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Dir {
    /// From its first strong letter; without one, right to left when true (the direction around it).
    Auto(bool),
    /// Always left to right: code, formulas' source, markers.
    Ltr,
}

impl ParaStyle {
    fn hash_into(&self, h: &mut FastHasher) {
        self.size.to_bits().hash(h);
        self.color.hash(h);
        self.bold.hash(h);
        self.mono.hash(h);
        self.line_height.to_bits().hash(h);
        self.dir.hash(h);
    }
}

struct ParaOut {
    height: f32,
    first_baseline: f32,
}

/// What layout needs to know about a top-level block's text, worked out once per parse.
#[derive(Clone, Copy, Default)]
struct BlockInfo {
    start: usize,
    end: usize,
    hash: u64,
    /// Has `[`: a link or footnote reference may depend on definitions elsewhere.
    bracket: bool,
    /// Has `[^`: footnote numbers depend on the order of reference.
    note: bool,
    /// An HTML block that shows nothing (a comment, a lone closing tag): hidden in a reader.
    empty_html: bool,
}

impl BlockInfo {
    fn of(text: &str, b: &Block) -> BlockInfo {
        let t = &text[b.range.clone()];
        let mut h = FastHasher::default();
        t.hash(&mut h);
        let bracket = t.contains('[');
        BlockInfo {
            start: b.range.start,
            end: b.range.end,
            hash: h.finish(),
            bracket,
            note: bracket && t.contains("[^"),
            empty_html: match &b.kind {
                BlockKind::Html { lines, .. } => crate::html_in::html_block_markdown(&joined_lines(text, lines)).trim().is_empty(),
                _ => false,
            },
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Ctx {
    color: u32,
    depth: u32,
    /// Paragraphs and headings inside centred HTML (aligned.rs).
    align: Align,
    /// The direction around: lists, quotes and tables right to left put their markers, bars and
    /// first column on the right; paragraphs without a strong letter read this way (bidi.rs).
    rtl: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
struct SpanState {
    bold: bool,
    italic: bool,
    mono: bool,
    strike: bool,
    underline: bool,
    /// 0 = inherit the paragraph colour
    color: u32,
    bg: u32,
    /// 1 = superscript, -1 = subscript (smaller, raised / lowered).
    sup: i8,
    /// One word (a `#tag`): no CJK–Latin gap inside, which would look like the space ending it.
    word: bool,
}

/// Which source positions show their markers: those of constructs containing the caret.
#[derive(Clone, Copy)]
pub(crate) struct Reveal {
    pub caret: Option<usize>,
    pub markers: bool,
}

impl Reveal {
    fn at(&self, r: &R) -> bool {
        self.caret.is_some_and(|c| r.start <= c && c <= r.end)
    }
    fn marks(&self, r: &R) -> bool {
        self.markers && self.at(r)
    }
}

#[derive(Default)]
struct Flat {
    text: String,
    spans: Vec<(R, SpanState)>,
    boxes: Vec<InlineBox>,
    box_keys: Vec<u64>,
    objs: Vec<BoxObj>,
    runs: Vec<MapRun>,
    /// Width available to the paragraph, for shrinking images (0 = no limit).
    max_w: f32,
    /// Boxes that are click targets once placed: (index in `objs`, source range, kind) —
    /// checkboxes, eyes of hidden content.
    clicks: Vec<(usize, R, TargetKind)>,
}

impl Flat {
    fn new(max_w: f32) -> Self {
        Flat { max_w, ..Flat::default() }
    }
    fn push_box(&mut self, obj: BoxObj, key: u64, r: R, span: SpanState, w: f32, h: f32, baseline: f32) {
        let index = self.text.len();
        self.atomic("\u{FFFC}", r, span);
        self.boxes.push(InlineBox {
            id: self.objs.len() as u64,
            kind: InlineBoxKind::InFlow,
            index,
            width: w,
            height: h,
            baseline: Some(baseline),
            vertical_align: VerticalAlign::BASELINE,
        });
        self.box_keys.push(key);
        self.objs.push(obj);
    }
    fn src(&mut self, source: &str, r: R, st: SpanState) {
        // A tab shows as the spaces up to the next stop every 4 columns (as code editors draw it;
        // fonts have no glyph for it). The caret steps over it as one character.
        if source[r.clone()].contains('\t') {
            let mut at = r.start;
            for (i, _) in source[r.clone()].match_indices('\t') {
                let t = r.start + i;
                if t > at {
                    self.src_plain(source, at..t, st);
                }
                let col = self.column();
                self.atomic(&"    "[..4 - col % 4], t..t + 1, st);
                at = t + 1;
            }
            if r.end > at {
                self.src_plain(source, at..r.end, st);
            }
            return;
        }
        self.src_plain(source, r, st);
    }
    /// Columns since the start of the shown line (Chinese, Japanese, Korean and full-width
    /// characters count two), for tab stops.
    fn column(&self) -> usize {
        let line = self.text.rsplit('\n').next().unwrap_or("");
        line.chars().map(|c| if is_wide(c) { 2 } else { 1 }).sum()
    }
    fn src_plain(&mut self, source: &str, r: R, st: SpanState) {
        let d = self.text.len();
        self.runs.push(MapRun { disp: d, src: r.start, dlen: r.len(), slen: r.len(), atomic: false });
        if r.is_empty() {
            return;
        }
        self.text.push_str(&source[r]);
        self.spans.push((d..self.text.len(), st));
    }
    fn atomic(&mut self, display: &str, r: R, st: SpanState) {
        let d = self.text.len();
        self.text.push_str(display);
        self.runs.push(MapRun { disp: d, src: r.start, dlen: display.len(), slen: r.len(), atomic: true });
        self.spans.push((d..self.text.len(), st));
    }
    fn placeholder(&mut self, at: usize) {
        if self.text.is_empty() {
            self.runs.clear();
            self.atomic(" ", at..at, SpanState::default());
        }
    }
}

/// East Asian wide and full-width characters (two columns in a monospaced font).
fn is_wide(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x115F | 0x2E80..=0x303E | 0x3041..=0x33FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF
        | 0xA000..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6
        | 0x20000..=0x3FFFD)
}

/// Collects one top-level block's output.
struct Lx {
    frames: Vec<CustomFrame>,
    items: Vec<Item>,
    places: Vec<ParaPlace>,
    targets: Vec<Target>,
    paras: Vec<u64>,
    embeds: Vec<crate::embed::EmbedBox>,
    scrolls: Vec<HScroll>,
    links: Vec<crate::links::HotLink>,
    foreign: Vec<crate::aside::Foreign>,
    base: usize,
    rv: Reveal,
    /// Laying out the document's own text (not an embedded note or HTML turned into Markdown):
    /// its wide tables can scroll (their offsets are kept by source position).
    own: bool,
}

impl Lx {
    fn new(base: usize, rv: Reveal) -> Lx {
        Lx {
            frames: Vec::new(),
            items: Vec::new(),
            places: Vec::new(),
            targets: Vec::new(),
            paras: Vec::new(),
            embeds: Vec::new(),
            scrolls: Vec::new(),
            links: Vec::new(),
            foreign: Vec::new(),
            base,
            rv,
            own: false,
        }
    }

    fn rel(&self, r: &R) -> R {
        r.start - self.base..r.end - self.base
    }
}

pub struct Engine {
    pub(crate) fcx: FontContext,
    lcx: LayoutContext<Paint>,
    pub fonts: FontRegistry,
    math_fonts: MathFonts,
    pub theme: Theme,
    theme_version: u64,
    pub(crate) text: String,
    pub(crate) doc: Doc,
    pub(crate) placed: Vec<Placed>,
    block_cache: HashMap<u64, Arc<LaidBlock>, FastBuild>,
    para_cache: HashMap<u64, ParaEntry, FastBuild>,
    /// Per top-level block, worked out once per parse (not at every layout, which a caret move
    /// also runs): its text's hash, whether it has `[` / `[^`, and for an HTML block whether it
    /// shows nothing.
    block_info: Vec<BlockInfo>,
    math_cache: HashMap<u64, Result<Arc<MathBox>, String>>,
    /// Image sources and the sizes the host reported.
    pub images: ImageStore,
    /// Images met while laying out the current top-level block.
    block_images: Vec<u32>,
    /// Custom blocks: registered fence languages the host draws, and their sizes.
    pub customs: CustomStore,
    block_customs: Vec<u32>,
    /// `[[…]]` targets and what the host said about them.
    pub wikis: crate::wiki::WikiStore,
    block_wikis: Vec<u32>,
    /// Ordinary links' addresses and what the host said about them (linkinfo.rs).
    pub link_infos: crate::linkinfo::LinkInfoStore,
    block_link_infos: Vec<u32>,
    /// While editing, a link's `(address "title")` is drawn as one link icon the caret steps
    /// over (the text and brackets still show). Off by default.
    pub collapse_link_urls: bool,
    /// While editing, formulas whose TeX is longer than `long_math_len` characters stay drawn
    /// with the caret at them (no source); the host edits them (longmath.rs). Off by default.
    pub collapse_long_math: bool,
    /// Hidden content for studying (hide.rs): on, which content the user showed / hid, and
    /// whether everything is shown.
    pub hide_on: bool,
    pub(crate) hide_toggled: Vec<usize>,
    pub(crate) hide_show_all: bool,
    pub long_math_len: u32,
    /// What `md_math_at` / `md_selected_math` last returned for the host to read (the TeX).
    pub(crate) math_tex_out: String,
    /// `![[note]]` embeds: the notes' Markdown the host gave.
    pub embeds: crate::embed::EmbedStore,
    block_embeds: Vec<u32>,
    /// Laying out an embedded note: embeds in it stay links.
    embed_depth: u32,
    /// The host gives notes for `![[note]]` (otherwise those stay links, as before).
    pub embeds_on: bool,
    /// Every `![[…]]` is a picture, its source `name|id` (parse.rs `with_wiki_images`).
    pub(crate) wiki_images: bool,
    /// Reads Joplin's Markdown instead of Obsidian's (parse.rs `with_joplin`).
    pub(crate) joplin: bool,
    /// Links alone on their line and `<video>` / `<audio>` are offered to the host as attachments
    /// (custom.rs `ATTACHMENT`).
    pub attachments_on: bool,
    /// Source mode (source.rs): the Markdown as written, coloured, one line after another.
    pub source_mode: bool,
    /// Source mode in the monospaced font (else the body font).
    pub source_mono: bool,
    /// An HTML note: never read as Markdown, shown in source mode only, coloured as HTML.
    pub html_note: bool,
    /// Source mode: a faint background on the caret's line.
    pub current_line: bool,
    /// Source mode: the look of each source range (source.rs `spans`), sorted by start.
    pub(crate) source_spans: Vec<(R, crate::source::Look)>,
    generation: u64,
    pub(crate) content_x: f32,
    /// The text column's width (last layout).
    pub(crate) column_w: f32,
    doc_height: f32,
    pub(crate) last_width: f32,
    pub paint_buf: PaintBuffer,
    pub stats: Stats,
    /// Show a caret and reveal the markers under it.
    pub editable: bool,
    /// Reveal markers (Typora / Obsidian style). Off = markers never shown; formulas still open.
    pub reveal_markers: bool,
    pub(crate) ed: EditState,
    /// Increases with every change of the text (not when only the reading of it changes: source
    /// mode, Joplin, hidden content … parse again without changing it).
    pub revision: u64,
    /// Brackets and quotes close themselves; a selection gets wrapped.
    pub auto_pair: bool,
    /// Full-width brackets and quotes pair as you type too (with a selection they always wrap).
    pub auto_pair_wide: bool,
    /// Keeps strings handed out through the C interface alive until the next such call.
    pub(crate) scratch: String,
    /// The last outline handed out through the C interface.
    pub(crate) outline_cache: Vec<crate::outline::Heading>,
    /// Page margins and column width.
    pub page: Page,
    /// Host theme overrides, applied on top of the light / dark theme.
    theme_colors: Vec<(u32, u32)>,
    theme_values: Vec<(u32, f32)>,
    theme_families: Vec<(u32, Arc<str>)>,
    /// `fonts::generation()` when this engine last laid out: fonts the host registered since
    /// then may change every paragraph.
    font_generation: u64,
    /// Host highlights drawn under the text: (source range, colour).
    pub underlays: Vec<(R, u32)>,
    /// Show only the first lines (maxlines.rs); 0: all.
    pub max_lines: u32,
    /// Tables too wide for the column as cards (`table_cards`): 0 never, 1 on narrow columns, 2 always.
    pub table_cards: u8,
    /// The host draws the selection itself (iOS: the system does, with its handles): not painted.
    pub host_selection: bool,
    /// Where the last layout cut the document for `max_lines`.
    pub(crate) truncation: Option<crate::maxlines::Truncation>,
    /// Properties panel (front matter): collapsed to its header (the host keeps the state).
    pub properties_collapsed: bool,
    /// The panel header's text (the host's language).
    pub properties_label: String,
    /// Show an empty properties bar with an add button on documents without front matter.
    pub properties_bar: bool,
    /// That bar after the last layout: height, items and buttons (relative to the text column top).
    pub(crate) bar: Option<(f32, Vec<Item>, Vec<Target>)>,
    pub(crate) bar_y: f32,
    /// Folded headings (line starts of top-level headings; see fold.rs).
    pub(crate) folds: Vec<usize>,
    /// `<details>` clicked open (or shut, for `open` ones), by block start; and every top-level
    /// `<details>` with whether it is folded now (details.rs).
    pub(crate) details_toggled: Vec<usize>,
    /// Foldable callouts clicked folded or open, by block start; and every foldable callout with
    /// whether it is folded now, in order (callout.rs).
    pub(crate) callout_toggled: Vec<usize>,
    pub(crate) callout_state: Vec<(usize, bool)>,
    /// Top-level blocks inside an open aligned HTML element (aligned.rs).
    pub(crate) aligned: Vec<(R, Align)>,
    /// Where the document's text is while it is laid out (`self.text` is moved out then): tells
    /// its own text from an embedded note's or an HTML block's.
    own_src: usize,
    pub(crate) details_state: Vec<(usize, bool)>,
    /// What the folds hide (source ranges), and whether the caret stops were cut to match.
    pub(crate) hidden: Vec<R>,
    pub(crate) stops_filtered: bool,
    /// The heading under the pointer (its line start): its fold arrow is shown.
    pub(crate) fold_hover: Option<usize>,
    /// Every foldable heading shows its arrow, not only the one under the pointer (touch screens,
    /// which have no pointer hovering).
    pub fold_arrows: bool,
    /// Increases when the user folds or opens a section (the host may keep the state).
    pub fold_revision: u64,
    /// A quarter-em gap between CJK and Latin text next to each other (display only).
    pub(crate) cjk_spacing: bool,
    /// Empty lines and blocks without a strong letter read right to left (`set_default_rtl`).
    pub(crate) default_rtl: bool,
    /// How far each wide table is scrolled sideways: (its start in the source, offset).
    pub(crate) table_scroll: Vec<(usize, f32)>,
    /// The caret (and text revision) a wide table was last scrolled to show.
    pub(crate) table_caret_seen: (usize, u64),
}

/// Page geometry (points). A negative value means automatic: left / right 6 % of the width
/// (16–56 pt), top 1.6 × and bottom 2 × the text size. `max_width` > 0 caps the text column,
/// centred between the margins. The document height is exactly top + content + bottom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Page {
    pub top: f32,
    pub left: f32,
    pub bottom: f32,
    pub right: f32,
    pub max_width: f32,
}

impl Default for Page {
    fn default() -> Self {
        Page { top: -1.0, left: -1.0, bottom: -1.0, right: -1.0, max_width: 0.0 }
    }
}

impl Engine {
    pub fn new(dark: bool, base_size: f32) -> Self {
        let t0 = Instant::now();
        let fcx = crate::fonts::shared_font_context();
        let mut e = Self {
            fcx,
            lcx: LayoutContext::new(),
            fonts: FontRegistry::default(),
            math_fonts: MathFonts::default(),
            theme: Theme::new(dark, base_size),
            theme_version: 1,
            text: String::new(),
            doc: parse_document(""),
            placed: Vec::new(),
            block_cache: HashMap::default(),
            para_cache: HashMap::default(),
            block_info: Vec::new(),
            math_cache: HashMap::new(),
            images: ImageStore::default(),
            block_images: Vec::new(),
            customs: CustomStore::default(),
            block_customs: Vec::new(),
            wikis: crate::wiki::WikiStore::default(),
            block_wikis: Vec::new(),
            link_infos: crate::linkinfo::LinkInfoStore::default(),
            block_link_infos: Vec::new(),
            collapse_link_urls: false,
            collapse_long_math: false,
            hide_on: false,
            hide_toggled: Vec::new(),
            hide_show_all: false,
            long_math_len: crate::longmath::DEFAULT_LEN,
            math_tex_out: String::new(),
            embeds: crate::embed::EmbedStore::default(),
            block_embeds: Vec::new(),
            embed_depth: 0,
            embeds_on: false,
            wiki_images: false,
            joplin: false,
            attachments_on: false,
            source_mode: false,
            source_mono: true,
            html_note: false,
            current_line: true,
            source_spans: Vec::new(),
            generation: 0,
            content_x: 0.0,
            column_w: 0.0,
            doc_height: 0.0,
            last_width: 0.0,
            paint_buf: PaintBuffer::default(),
            stats: Stats::default(),
            editable: false,
            reveal_markers: true,
            ed: EditState::default(),
            revision: 0,
            auto_pair: true,
            auto_pair_wide: true,
            scratch: String::new(),
            outline_cache: Vec::new(),
            page: Page::default(),
            theme_colors: Vec::new(),
            theme_values: Vec::new(),
            theme_families: Vec::new(),
            font_generation: crate::fonts::generation(),
            underlays: Vec::new(),
            max_lines: 0,
            table_cards: 0,
            host_selection: false,
            truncation: None,
            properties_collapsed: false,
            properties_label: "Properties".to_string(),
            properties_bar: false,
            bar: None,
            bar_y: 0.0,
            folds: Vec::new(),
            details_toggled: Vec::new(),
            callout_toggled: Vec::new(),
            callout_state: Vec::new(),
            aligned: Vec::new(),
            own_src: 0,
            details_state: Vec::new(),
            hidden: Vec::new(),
            stops_filtered: false,
            fold_hover: None,
            fold_arrows: false,
            fold_revision: 0,
            cjk_spacing: false,
            default_rtl: false,
            table_scroll: Vec::new(),
            table_caret_seen: (usize::MAX, 0),
        };
        e.stats.init_ms = ms(t0);
        e
    }

    pub fn set_theme(&mut self, dark: bool, base_size: f32) {
        if self.theme.dark != dark || self.theme.base_size != base_size {
            self.rebuild_theme(dark, base_size);
        }
    }

    fn rebuild_theme(&mut self, dark: bool, base_size: f32) {
        self.theme = Theme::new(dark, base_size);
        self.theme.apply(&self.theme_colors, &self.theme_values);
        self.theme.apply_families(&self.theme_families);
        self.theme_version += 1;
    }

    /// A quarter-em gap between Chinese / Japanese characters and Latin letters or digits right
    /// next to them, as Word and CSS `text-autospace` add (off by default). Only the display
    /// changes: the text, copying and the caret stops stay as written.
    pub fn set_cjk_spacing(&mut self, on: bool) {
        if self.cjk_spacing != on {
            self.cjk_spacing = on;
            // Every shaped paragraph and laid-out block changes.
            self.theme_version += 1;
            self.relayout();
        }
    }

    /// The document's own direction (off: left to right). Every paragraph, heading, list item,
    /// quote and table still reads in the direction of its first strong letter (bidi.rs); this is
    /// the direction of those without one — empty lines, digits only — and of source-mode lines.
    /// For a right-to-left interface (Arabic, Hebrew, Persian, Urdu) or such notes.
    pub fn set_default_rtl(&mut self, on: bool) {
        if self.default_rtl != on {
            self.default_rtl = on;
            self.theme_version += 1;
            self.relayout();
        }
    }

    /// Every `![[…]]` is a picture, whatever its extension (off by default), for hosts whose
    /// `![[…]]` always name pictures: `![[name|id|300]]` asks the host for `name|id` (a last part
    /// that is a size is the size), shows `name` while it loads. Parses the document again.
    pub fn set_wiki_images(&mut self, on: bool) {
        if self.wiki_images != on {
            self.wiki_images = on;
            self.reparse();
            self.relayout();
        }
    }

    /// While editing, a link's `(address "title")` shows as one link icon (see `collapse_link_urls`).
    pub fn set_collapse_link_urls(&mut self, on: bool) {
        if self.collapse_link_urls != on {
            self.collapse_link_urls = on;
            let (a, f) = (self.ed.anchor, self.ed.focus);
            self.ed.anchor = self.snap(a, 0);
            self.ed.focus = self.snap(f, 0);
            self.relayout();
        }
    }

    /// Whether links' addresses are drawn as icons now (editing, markers shown, not source mode).
    pub(crate) fn collapsing_urls(&self) -> bool {
        self.collapse_link_urls && self.editable && self.reveal_markers && !self.source_view()
    }

    /// The host describes ordinary links (`linkinfo.rs`); off forgets every answer.
    pub fn set_link_info(&mut self, on: bool) {
        if self.link_infos.on != on {
            self.link_infos.on = on;
            self.link_infos.reset();
            self.relayout();
        }
    }

    /// Parses `text` as this engine reads Markdown (`wiki_images`, `joplin`); in source mode one
    /// plain paragraph per line (everything shown as written).
    pub(crate) fn parse(&self, text: &str) -> Doc {
        if self.source_view() {
            return crate::parse::plain_document(text);
        }
        self.parsing(|| parse_document(text))
    }

    /// Runs `f` with the document read as Markdown whatever the mode (the outline, headings).
    pub(crate) fn with_markdown_doc<T>(&self, f: impl FnOnce(&Doc) -> T) -> T {
        if !self.source_view() {
            return f(&self.doc);
        }
        let doc = if self.html_note { crate::parse::plain_document("") } else { self.parsing(|| parse_document(&self.text)) };
        f(&doc)
    }

    /// Shown as source: source mode, or an HTML note.
    pub fn source_view(&self) -> bool {
        self.source_mode || self.html_note
    }

    /// Source mode on or off (the selection, history and text stay; nothing is a change).
    pub fn set_source_mode(&mut self, on: bool) {
        if self.source_mode == on {
            return;
        }
        self.source_mode = on;
        self.reparse();
        self.theme_version += 1;
        // Back in the live view the caret may sit where markers are hidden now.
        let (a, f) = (self.ed.anchor, self.ed.focus);
        self.ed.anchor = self.snap(a.min(self.text.len()), 0);
        self.ed.focus = self.snap(f.min(self.text.len()), 0);
        self.relayout();
    }

    /// Source mode in the monospaced font or the body font.
    pub fn set_source_font(&mut self, mono: bool) {
        if self.source_mono != mono {
            self.source_mono = mono;
            self.theme_version += 1;
            self.relayout();
        }
    }

    /// An HTML note (Joplin's markup_language 2): source only, coloured as HTML.
    pub fn set_html_note(&mut self, on: bool) {
        if self.html_note != on {
            self.html_note = on;
            self.reparse();
            self.theme_version += 1;
            self.relayout();
        }
    }

    /// The looks of the source (source mode only).
    fn update_source_spans(&mut self) {
        self.source_spans = if !self.source_view() {
            Vec::new()
        } else if self.html_note {
            crate::source::html_spans(&self.text)
        } else {
            let doc = self.parsing(|| std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| parse_document(&self.text))).ok());
            doc.map(|d| crate::source::spans(&self.text, &d)).unwrap_or_default()
        };
    }

    /// Runs `f` (a parse) with this engine's reading of Markdown.
    pub(crate) fn parsing<T>(&self, f: impl FnOnce() -> T) -> T {
        let (w, j, s) = (self.wiki_images, self.joplin, self.hide_on);
        crate::parse::with_joplin(j, || crate::parse::with_wiki_images(w, || crate::parse::with_spoilers(s, f)))
    }

    /// Reads Joplin's Markdown (markdown-it with Joplin's defaults) instead of Obsidian's: no
    /// `#tags`, `%%comments%%`, `[[links]]` / `![[embeds]]`, callouts, table cell merges or image
    /// sizes in the alternative text; task boxes only in bullet lists; bare domains are links.
    /// Parses the document again.
    pub fn set_joplin(&mut self, on: bool) {
        if self.joplin != on {
            self.joplin = on;
            self.reparse();
            self.relayout();
        }
    }

    /// Overrides one colour of the theme (`theme::keys`); kept across `set_theme`.
    pub fn set_theme_color(&mut self, key: u32, rgba: u32) {
        self.theme_colors.retain(|(k, _)| *k != key);
        self.theme_colors.push((key, rgba));
        self.rebuild_theme(self.theme.dark, self.theme.base_size);
    }

    /// Overrides a heading size / heading space / list indent (`theme::keys`); kept across `set_theme`.
    pub fn set_theme_value(&mut self, key: u32, value: f32) {
        self.theme_values.retain(|(k, _)| *k != key);
        self.theme_values.push((key, value));
        self.rebuild_theme(self.theme.dark, self.theme.base_size);
    }

    /// Replaces the body or code font family list (`theme::keys::FAMILY_*`, CSS-style:
    /// `"Inter", "Noto Sans SC", sans-serif`); empty goes back to the built-in list. Kept across
    /// `set_theme`.
    pub fn set_theme_family(&mut self, key: u32, families: &str) {
        self.theme_families.retain(|(k, _)| *k != key);
        if !families.trim().is_empty() {
            self.theme_families.push((key, Arc::from(families)));
        }
        self.rebuild_theme(self.theme.dark, self.theme.base_size);
        self.fonts_changed();
    }

    /// Fonts changed (registered, or another family list): formulas and their fallback fonts are
    /// worked out again, every paragraph is shaped again.
    fn fonts_changed(&mut self) {
        self.font_generation = crate::fonts::generation();
        self.math_cache = HashMap::new();
        self.math_fonts = MathFonts::default();
        self.theme_version += 1;
    }

    /// Back to the built-in light / dark theme.
    pub fn reset_theme_overrides(&mut self) {
        self.theme_colors.clear();
        self.theme_values.clear();
        if !self.theme_families.is_empty() {
            self.theme_families.clear();
            self.fonts_changed();
        }
        self.rebuild_theme(self.theme.dark, self.theme.base_size);
    }

    /// Replaces the whole document; the selection goes to the start and the history is cleared.
    pub fn set_text(&mut self, text: String) {
        let old = std::mem::replace(&mut self.text, text);
        // Tables before which the text is the same (a reply streaming in) stay scrolled.
        let new = self.text.as_bytes();
        self.table_scroll.retain(|&(p, _)| p <= old.len() && p <= new.len() && old.as_bytes()[..p] == new[..p]);
        self.details_toggled.retain(|&p| p <= old.len() && p <= new.len() && old.as_bytes()[..p] == new[..p]);
        self.hide_toggled.retain(|&p| p <= old.len() && p <= new.len() && old.as_bytes()[..p] == new[..p]);
        self.callout_toggled.retain(|&p| p <= old.len() && p <= new.len() && old.as_bytes()[..p] == new[..p]);
        // Another document: nothing folded (the host may set its folds again).
        self.folds.clear();
        self.fold_hover = None;
        self.revision += 1;
        self.reparse();
        self.ed = EditState::default();
        // The caret starts after the front matter, so its source is not shown on opening.
        let start = match self.doc.blocks.first() {
            Some(b) if matches!(b.kind, BlockKind::FrontMatter { .. }) => (b.range.end + 1).min(self.text.len()),
            _ => 0,
        };
        let p = self.snap(start, 1);
        self.ed.anchor = p;
        self.ed.focus = p;
    }

    /// Parses the whole text again. Callers that changed the text bump `revision` themselves.
    pub(crate) fn reparse(&mut self) {
        let t0 = Instant::now();
        // A parser bug must not take the host down: show the text plainly instead.
        let (w, j, s) = (self.wiki_images, self.joplin, self.hide_on);
        let text = &self.text;
        self.doc = if self.source_mode || self.html_note {
            crate::parse::plain_document(text)
        } else {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                crate::parse::with_joplin(j, || crate::parse::with_wiki_images(w, || crate::parse::with_spoilers(s, || parse_document(text))))
            }))
                .unwrap_or_else(|_| crate::parse::plain_document(text))
        };
        self.update_source_spans();
        self.block_info = self.doc.blocks.iter().map(|b| BlockInfo::of(&self.text, b)).collect();
        self.stats.chars = self.text.chars().count() as u32;
        self.stops_filtered = false;
        self.after_parse(t0);
    }

    /// After an edit at `at` (`removed` replaced by `inserted`): parses only the paragraph it is in
    /// when that is enough (typing in a paragraph: parse.rs `reparse_edit`), else the whole document.
    pub(crate) fn reparse_edit(&mut self, at: usize, removed: &str, inserted: &str) {
        self.revision += 1;
        // Source mode: the plain document is cheap to make whole, and the colours need the whole parse.
        if self.source_view() {
            return self.reparse();
        }
        let t0 = Instant::now();
        let (w, j, s) = (self.wiki_images, self.joplin, self.hide_on);
        let Some(k) = crate::parse::with_joplin(j, || {
            crate::parse::with_wiki_images(w, || crate::parse::with_spoilers(s, || crate::parse::reparse_edit(&mut self.doc, &self.text, at, removed, inserted)))
        }) else {
            self.reparse();
            return;
        };
        // Debug builds and tests check it against a whole parse.
        #[cfg(debug_assertions)]
        {
            let whole = self.parse(&self.text);
            assert!(crate::parse::same_doc(&self.doc, &whole), "incremental parse differs after replacing {removed:?} by {inserted:?} at {at}");
        }
        let delta = inserted.len() as isize - removed.len() as isize;
        if let Some(info) = self.doc.blocks.get(k).map(|b| BlockInfo::of(&self.text, b)) {
            self.block_info[k] = info;
        }
        for i in self.block_info.iter_mut().skip(k + 1) {
            i.start = (i.start as isize + delta) as usize;
            i.end = (i.end as isize + delta) as usize;
        }
        self.stats.chars = (self.stats.chars as isize + inserted.chars().count() as isize - removed.chars().count() as isize).max(0) as u32;
        // (Stops a fold took away are worked out again from the blocks: `stops_filtered` stays.)
        self.after_parse(t0);
    }

    /// What follows any parse: find matches, centred spans, the selection in an embedded note, folds.
    fn after_parse(&mut self, t0: Instant) {
        let found = self.ed.find.as_ref().map(|f| self.find_matches_for(&f.query, f.case, f.source));
        if let (Some((m, p)), Some(f)) = (found, self.ed.find.as_mut()) {
            f.matches = m;
            f.pieces = p;
        }
        self.aligned = self.aligned_spans();
        // Offsets in an embedded note do not survive a change of the document.
        self.ed.aside = None;
        self.stats.parse_ms = ms(t0);
        self.stats.blocks = self.doc.blocks.len() as u32;
        self.apply_folds();
    }

    pub fn source(&self) -> &str {
        &self.text
    }

    pub fn doc_height(&self) -> f32 {
        self.doc_height
    }

    /// Frees everything layout keeps (paragraph, block and formula caches, the laid-out document,
    /// draw buffers) for an engine that is off screen. The text, selection, undo history and host
    /// answers stay; call `layout` again before painting or asking for geometry.
    pub fn purge_caches(&mut self) {
        self.block_cache = HashMap::default();
        self.para_cache = HashMap::default();
        self.math_cache = HashMap::new();
        self.placed = Vec::new();
        self.paint_buf = PaintBuffer::default();
        self.lcx = LayoutContext::new();
        self.outline_cache = Vec::new();
        self.scratch = String::new();
        self.doc_height = 0.0;
    }

    pub(crate) fn relayout(&mut self) {
        if self.last_width > 0.0 {
            self.layout(self.last_width);
        }
    }

    /// Lays out the whole document at `width` (points). Returns the document height.
    pub fn layout(&mut self, width: f32) -> f32 {
        // No width yet (a view not sized): nothing to lay out.
        if width <= 0.0 {
            return self.doc_height;
        }
        let t0 = Instant::now();
        if self.font_generation != crate::fonts::generation() {
            self.fonts_changed();
        }
        self.last_width = width;
        self.generation += 1;
        self.unfold_selection();
        self.embed_depth = 0;
        let hidden = self.hidden.clone();
        let folded_away = Arc::new(blank_block(&[], 0, true, 0.0, 0.0, 0.0));
        self.stats.blocks_reused = 0;
        self.stats.paras_shaped = 0;
        self.stats.paras_rebroken = 0;
        self.stats.maths_typeset = 0;

        let pg = self.page;
        let auto_x = (width * 0.06).clamp(16.0, 56.0);
        let left = if pg.left >= 0.0 { pg.left } else { auto_x };
        let right = if pg.right >= 0.0 { pg.right } else { auto_x };
        let avail = (width - left - right).max(if pg.left >= 0.0 && pg.right >= 0.0 { 20.0 } else { 120.0 });
        let content_w = if pg.max_width > 0.0 { avail.min(pg.max_width) } else { avail };
        // A capped column is centred in the space between the margins.
        self.content_x = left + (avail - content_w) / 2.0;
        self.column_w = content_w;
        let base = self.theme.base_size;
        let line_h = base * 1.65;
        let rv = Reveal { caret: self.editable.then(|| self.reveal_caret()), markers: self.reveal_markers };
        let text = std::mem::take(&mut self.text);
        self.own_src = text.as_ptr() as usize;
        let blocks = std::mem::take(&mut self.doc.blocks);
        let n = blocks.len();
        let mut y = if pg.top >= 0.0 { pg.top } else { base * 1.6 };
        // The empty properties bar (no front matter yet): its add button makes one.
        self.bar = None;
        // (`blocks` holds the document's blocks here: `self.doc.blocks` was moved out above.)
        if self.properties_bar && self.editable && !matches!(blocks.first().map(|b| &b.kind), Some(BlockKind::FrontMatter { .. })) {
            let mut lx = Lx::new(0, Reveal { caret: None, markers: false });
            let ctx = Ctx { color: self.theme.text, depth: 0, align: Align::None, rtl: self.default_rtl };
            let h = self.properties_header(0.0, 0.0, content_w, ctx, true, true, false, &mut lx);
            let h = h + base * 0.7 * 2.0;
            lx.items.insert(0, Item::Rect { x: 0.0, y: 0.0, w: content_w, h, color: self.theme.code_block_bg, radius: 6.0 });
            self.bar_y = y;
            self.bar = Some((h, lx.items, lx.targets));
            y += h + base * 0.85;
        }
        let mut placed = Vec::with_capacity(n);
        let mut live: HashSet<u64, FastBuild> = HashSet::with_capacity_and_hasher(n, FastBuild::default());
        // The last block shown (blocks in a folded section take no room and no gap).
        let mut prev: Option<usize> = None;
        for (k, b) in blocks.iter().enumerate() {
            if hidden.iter().any(|h| h.start <= b.range.start && b.range.end <= h.end) {
                placed.push(Placed { y, src: b.range.clone(), block: folded_away.clone() });
                continue;
            }
            let blank = matches!(b.kind, BlockKind::Blank { .. });
            if let Some(j) = prev.filter(|&j| !blank && !matches!(blocks[j].kind, BlockKind::Blank { .. }) && !self.hidden(&text, b)) {
                y += if both_link_defs(&blocks[j], b) { base * 0.15 } else { self.gap_before(b) };
            }
            prev = Some(k);
            let laid = if let BlockKind::Blank { lines, sep } = &b.kind {
                let gap = match self.next_shown(&text, &blocks, k) {
                    Some(j) if !self.gap_taken(&text, &blocks, k) => self.gap_before(&blocks[j]),
                    _ => 0.0,
                };
                let open = self.open_line_in(&b.range);
                // Blank lines are cached too (made anew, thousands of them cost a caret move).
                let edge = !sep || open;
                let key = {
                    let mut h = FastHasher::default();
                    ("blank", edge, gap.to_bits(), line_h.to_bits(), content_w.to_bits()).hash(&mut h);
                    for l in lines {
                        (l.start - b.range.start, l.end - b.range.start).hash(&mut h);
                    }
                    h.finish()
                };
                live.insert(key);
                match self.block_cache.get(&key) {
                    Some(lb) => lb.clone(),
                    None => {
                        let lb = Arc::new(blank_block(lines, b.range.start, edge, gap, line_h, content_w));
                        self.block_cache.insert(key, lb.clone());
                        lb
                    }
                }
            } else {
                let key = {
                    let mut h = FastHasher::default();
                    let info = self.block_info.get(k).copied().unwrap_or_default();
                    info.hash.hash(&mut h);
                    content_w.to_bits().hash(&mut h);
                    self.theme_version.hash(&mut h);
                    self.customs.version.hash(&mut h);
                    reveal_sig(&text, b, rv, self.properties_collapsed, self.embeds_on).hash(&mut h);
                    // Read-only views hide link definitions and empty HTML.
                    self.editable.hash(&mut h);
                    (self.embeds_on, self.wiki_images).hash(&mut h);
                    (self.collapsing_urls(), self.link_infos.on, self.collapsing_math()).hash(&mut h);
                    // Hidden content shown or not (hide.rs).
                    self.hide_sig(&b.range).hash(&mut h);
                    // Foldable callouts folded or open (callout.rs).
                    self.callout_sig(&b.range).hash(&mut h);
                    // A link address a find opened in this block.
                    self.ed.expanded.as_ref().filter(|p| b.range.start <= p.start && p.end <= b.range.end).map(|p| (p.start - b.range.start, p.len())).hash(&mut h);
                    // `[x]` / `[^x]` are references only while something defines them.
                    if info.bracket {
                        self.doc.refs_sig.hash(&mut h);
                    }
                    // Footnote numbers follow the order of reference in the whole document.
                    if info.note {
                        self.doc.notes_sig.hash(&mut h);
                    }
                    if matches!(b.kind, BlockKind::FrontMatter { .. }) {
                        (self.properties_collapsed, self.editable, &self.properties_label).hash(&mut h);
                    }
                    if matches!(b.kind, BlockKind::Html { .. }) {
                        self.details_state_at(b.range.start).hash(&mut h);
                    }
                    self.span_align(&b.range).hash(&mut h);
                    self.default_rtl.hash(&mut h);
                    if self.table_cards != 0 && block_has_table(b) {
                        self.table_cards.hash(&mut h);
                    }
                    if self.source_view() {
                        (self.source_mono, self.source_sig(&b.range)).hash(&mut h);
                    }
                    h.finish()
                };
                live.insert(key);
                let cached = self.block_cache.get(&key).filter(|lb| {
                    (lb.images.is_empty() || lb.image_sig == self.images.signature(&lb.images))
                        && (lb.customs.is_empty() || lb.custom_sig == self.customs.signature(&lb.customs))
                        && (lb.wikis.is_empty() || lb.wiki_sig == self.wikis.signature(&lb.wikis))
                        && (lb.link_infos.is_empty() || lb.link_info_sig == self.link_infos.signature(&lb.link_infos))
                        && (lb.embeds.is_empty() || lb.embed_sig == self.embeds.signature(&lb.embeds))
                });
                let lb = match cached {
                    Some(lb) => {
                        self.stats.blocks_reused += 1;
                        for p in &lb.paras {
                            if let Some(e) = self.para_cache.get_mut(p) {
                                e.used = self.generation;
                            }
                        }
                        lb.clone()
                    }
                    None => {
                        let mut lx = Lx::new(b.range.start, rv);
                        lx.own = true;
                        let ctx = Ctx { color: self.theme.text, depth: 0, align: self.span_align(&b.range), rtl: self.default_rtl };
                        self.block_images.clear();
                        self.block_customs.clear();
                        self.block_wikis.clear();
                        self.block_link_infos.clear();
                        self.block_embeds.clear();
                        let laid = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.layout_block(&text, b, 0.0, 0.0, content_w, ctx, &mut lx)));
                        let h = match laid {
                            Ok((h, _)) => h,
                            // A layout bug in this block: show its source as plain text.
                            Err(_) => {
                                lx = Lx::new(b.range.start, rv);
                                let st = self.body(ctx);
                                let mut f = Flat::new(content_w);
                                f.src(&text, b.range.clone(), SpanState::default());
                                f.placeholder(b.range.start);
                                self.place(f, &st, content_w, 0.0, 0.0, &mut lx, true).height
                            }
                        };
                        let mut images = std::mem::take(&mut self.block_images);
                        images.sort_unstable();
                        images.dedup();
                        let image_sig = self.images.signature(&images);
                        let customs = std::mem::take(&mut self.block_customs);
                        let custom_sig = self.customs.signature(&customs);
                        let mut wikis = std::mem::take(&mut self.block_wikis);
                        wikis.sort_unstable();
                        wikis.dedup();
                        let wiki_sig = self.wikis.signature(&wikis);
                        let mut link_infos = std::mem::take(&mut self.block_link_infos);
                        link_infos.sort_unstable();
                        link_infos.dedup();
                        let link_info_sig = self.link_infos.signature(&link_infos);
                        let embeds = std::mem::take(&mut self.block_embeds);
                        let embed_sig = self.embeds.signature(&embeds);
                        let lb = Arc::new(LaidBlock {
                            height: h,
                            items: lx.items,
                            paras: lx.paras,
                            places: lx.places,
                            targets: lx.targets,
                            images,
                            image_sig,
                            customs,
                            custom_sig,
                            frames: lx.frames,
                            wikis,
                            wiki_sig,
                            link_infos,
                            link_info_sig,
                            embeds,
                            embed_sig,
                            embed_boxes: lx.embeds,
                            scrolls: lx.scrolls,
                            links: lx.links,
                            foreign: lx.foreign,
                        });
                        self.block_cache.insert(key, lb.clone());
                        lb
                    }
                };
                self.scrolled(lb, key, b.range.start, &mut live)
            };
            let h = laid.height;
            placed.push(Placed { y, src: b.range.clone(), block: laid });
            y += h;
        }
        self.text = text;
        self.doc.blocks = blocks;
        self.block_cache.retain(|k, _| live.contains(k));
        let gen_ = self.generation;
        self.para_cache.retain(|_, e| e.used == gen_);
        self.placed = placed;
        self.truncation = self.work_out_truncation();
        let y = self.truncation.as_ref().map_or(y, |t| t.cut);
        self.doc_height = y + if pg.bottom >= 0.0 { pg.bottom } else { base * 2.0 };
        self.stats.layout_ms = ms(t0);
        // The caret moved into a wide table's hidden part: scroll the table to show it.
        if self.editable && (self.ed.focus, self.revision) != self.table_caret_seen {
            self.table_caret_seen = (self.ed.focus, self.revision);
            if self.reveal_caret_in_table() {
                return self.layout(width);
            }
        }
        self.doc_height
    }

    /// `lb` with its wide tables scrolled to their offsets (a shifted copy, cached like the block).
    fn scrolled(&mut self, lb: Arc<LaidBlock>, key: u64, start: usize, live: &mut HashSet<u64, FastBuild>) -> Arc<LaidBlock> {
        if lb.scrolls.is_empty() {
            return lb;
        }
        let offs: Vec<f32> = lb
            .scrolls
            .iter()
            .map(|s| {
                let kept = self.table_offset(start + s.rel).clamp(0.0, s.max_offset());
                if s.rtl { s.max_offset() - kept } else { kept }
            })
            .collect();
        if offs.iter().all(|o| *o == 0.0) {
            return lb;
        }
        let k2 = {
            let mut h = FastHasher::default();
            // The block is laid out again under the same key when an image, a custom block, a
            // link target or an embed got its answer: those change the copy too.
            (key, "scrolled", lb.image_sig, lb.custom_sig, lb.wiki_sig, lb.link_info_sig, lb.embed_sig).hash(&mut h);
            for o in &offs {
                o.to_bits().hash(&mut h);
            }
            h.finish()
        };
        live.insert(k2);
        if let Some(b) = self.block_cache.get(&k2) {
            return b.clone();
        }
        let b = Arc::new(shift_tables(&lb, &offs));
        self.block_cache.insert(k2, b.clone());
        b
    }

    /// Fills `paint_buf` with the commands of every block intersecting `y0..y1` (document space),
    /// then the selection and the input method's marked-text underline.
    pub fn paint(&mut self, y0: f32, y1: f32) {
        let t0 = Instant::now();
        self.paint_buf.clear();
        // A line limit (maxlines.rs): nothing below the last line shown.
        let cut = self.truncation.as_ref().map(|t| t.cut);
        let y1 = cut.map_or(y1, |c| y1.min(c));
        if let Some(c) = cut {
            self.paint_buf.push(&Item::Clip { x: -1e6, y: -1e6, w: 2e6, h: c + 1e6 }, 0.0, 0.0);
        }
        let start = self.placed.partition_point(|p| p.y + p.block.height < y0);
        if let Some((h, items, _)) = &self.bar {
            if self.bar_y < y1 && self.bar_y + h > y0 {
                for it in items {
                    self.paint_buf.push(it, self.content_x, self.bar_y);
                }
            }
        }
        // Host highlights under the text (marked passages in a read-only view).
        if !self.underlays.is_empty() {
            for (r, color) in self.underlays.clone() {
                for q in self.range_rects(r.start, r.end, y0, y1) {
                    self.paint_buf.push(&Item::Rect { x: q.0, y: q.1, w: q.2, h: q.3, color, radius: 3.0 }, 0.0, 0.0);
                }
            }
        }
        // Source mode: the caret's line, across the whole width.
        if self.source_view() && self.current_line && self.editable && self.ed.anchor == self.ed.focus {
            let f = self.ed.focus;
            let k = self.placed.partition_point(|p| p.src.end < f).min(self.placed.len().saturating_sub(1));
            if let Some(p) = self.placed.get(k).filter(|p| p.src.start <= f && f <= p.src.end && p.y < y1 && p.y + p.block.height > y0) {
                let it = Item::Rect { x: -self.content_x, y: 0.0, w: self.last_width, h: p.block.height, color: self.theme.current_line, radius: 0.0 };
                self.paint_buf.push(&it, self.content_x, p.y);
            }
        }
        let (track, thumb) = (with_alpha(self.theme.muted, 0x1C), with_alpha(self.theme.muted, 0x70));
        for p in &self.placed[start..] {
            if p.y > y1 {
                break;
            }
            if self.truncation.is_some() {
                for it in &p.block.items {
                    if let Some(it) = self.truncated_item(it, self.content_x, p.y) {
                        self.paint_buf.push(&it, self.content_x, p.y);
                    }
                }
            } else {
                for it in &p.block.items {
                    self.paint_buf.push(it, self.content_x, p.y);
                }
            }
            // Wide tables: a scroll bar under each.
            for s in &p.block.scrolls {
                let (t, b) = crate::hscroll::bar_rects(s);
                for (r, color) in [(t, track), (b, thumb)] {
                    self.paint_buf.push(&Item::Rect { x: r.0, y: r.1, w: r.2, h: r.3, color, radius: r.3 / 2.0 }, self.content_x, p.y);
                }
            }
        }
        self.paint_folds(y0, y1);
        if let Some(f) = &self.ed.find {
            let end = self.placed[start..].iter().take_while(|p| p.y <= y1).last().map_or(0, |p| p.src.end);
            let vs = self.placed.get(start).map_or(0, |p| p.src.start);
            let i = f.matches.partition_point(|m| m.end < vs);
            let visible: Vec<Range<usize>> = f.matches[i..].iter().take_while(|m| m.start <= end).take(2000).cloned().collect();
            let color = self.theme.find_bg;
            for m in visible {
                for r in self.range_rects(m.start, m.end, y0, y1) {
                    self.paint_buf.push(&Item::Rect { x: r.0, y: r.1, w: r.2, h: r.3, color, radius: 2.0 }, 0.0, 0.0);
                }
            }
        }
        // The selection is drawn in read-only views too (selecting to copy).
        let (lo, hi) = self.ed.range();
        let color = with_alpha(self.theme.accent, if self.theme.dark { 0x55 } else { 0x40 });
        if lo < hi && !self.host_selection {
            for r in self.range_rects(lo, hi, y0, y1) {
                self.paint_buf.push(&Item::Rect { x: r.0, y: r.1, w: r.2, h: r.3, color, radius: 0.0 }, 0.0, 0.0);
            }
        }
        // A selection in an embedded note or an HTML block (aside.rs).
        for r in self.aside_rects(y0, y1) {
            self.paint_buf.push(&Item::Rect { x: r.0, y: r.1, w: r.2, h: r.3, color, radius: 0.0 }, 0.0, 0.0);
        }
        if self.editable {
            if let Some(m) = self.ed.marked.clone() {
                for r in self.range_rects(m.start, m.end, y0, y1) {
                    let item = Item::Rect { x: r.0, y: r.1 + r.3 - 2.0, w: r.2, h: 1.5, color: self.theme.text, radius: 0.0 };
                    self.paint_buf.push(&item, 0.0, 0.0);
                }
            }
        }
        if let Some(el) = self.truncation.as_ref().and_then(|t| t.ellipsis.as_ref()) {
            self.paint_buf.push(&el.item, 0.0, 0.0);
        }
        if cut.is_some() {
            self.paint_buf.push(&Item::Unclip, 0.0, 0.0);
        }
        self.stats.cmds = self.paint_buf.cmds.len() as u32;
        self.stats.glyphs = self.paint_buf.glyph_ids.len() as u32;
        self.stats.paint_ms = ms(t0);
    }

    /// Blocks a read-only view does not show (no height, no gap): link reference definitions and
    /// HTML that shows nothing (a comment, a lone `</details>`).
    fn hidden(&self, src: &str, b: &Block) -> bool {
        !self.editable
            && match &b.kind {
                BlockKind::LinkDef { .. } | BlockKind::Comment { .. } => true,
                // (Top-level ones were worked out when parsing.)
                BlockKind::Html { lines, .. } => match self.block_info.binary_search_by_key(&b.range.start, |i| i.start) {
                    Ok(k) if self.block_info[k].end == b.range.end => self.block_info[k].empty_html,
                    _ => crate::html_in::html_block_markdown(&joined_lines(src, lines)).trim().is_empty(),
                },
                _ => false,
            }
    }

    /// Whether the blank lines at `k` follow hidden blocks that already have a gap before them
    /// (or open the container): then they add none, so hiding leaves one gap, not two.
    fn gap_taken(&self, src: &str, blocks: &[Block], k: usize) -> bool {
        let mut j = k;
        // Folded blocks (a folded `<details>` before its hidden `</details>`) gave no gap either.
        let folded = |b: &Block| self.hidden.iter().any(|h| h.start <= b.range.start && b.range.end <= h.end);
        while j > 0 && (self.hidden(src, &blocks[j - 1]) || folded(&blocks[j - 1])) {
            j -= 1;
        }
        j < k && (j == 0 || matches!(blocks[j - 1].kind, BlockKind::Blank { .. }))
    }

    /// The block after blank lines `k` that their gap is for: the next one shown (hidden link
    /// definitions and comments, and the blank lines after them, which add no gap, skipped).
    fn next_shown(&self, src: &str, blocks: &[Block], k: usize) -> Option<usize> {
        (k + 1..blocks.len()).find(|&j| !matches!(blocks[j].kind, BlockKind::Blank { .. }) && !self.hidden(src, &blocks[j]))
    }

    /// Whether the empty line Enter just made (drawn as a line, not a gap) is in `r`.
    fn open_line_in(&self, r: &R) -> bool {
        self.editable && self.ed.open_line.is_some_and(|p| r.start <= p && p <= r.end)
    }

    fn gap_before(&self, b: &Block) -> f32 {
        let base = self.theme.base_size;
        // Source mode: lines follow each other at the same height.
        if self.source_view() {
            return 0.0;
        }
        match b.kind {
            BlockKind::Heading { level, .. } => base * self.theme.heading_gap[(level as usize).clamp(1, 6) - 1],
            _ => base * 0.85,
        }
    }

    fn body(&self, ctx: Ctx) -> ParaStyle {
        ParaStyle { size: self.theme.base_size, color: ctx.color, bold: false, mono: false, line_height: 1.65, align: ctx.align, dir: Dir::Auto(ctx.rtl) }
    }

    fn marker_span(&self) -> SpanState {
        SpanState { color: self.theme.marker, ..SpanState::default() }
    }

    // -----------------------------------------------------------------------
    // Blocks
    // -----------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn layout_blocks(&mut self, src: &str, blocks: &[Block], x: f32, y: f32, w: f32, ctx: Ctx, lx: &mut Lx) -> (f32, Option<f32>) {
        let base = self.theme.base_size;
        let mut cy = y;
        let mut first = None;
        for (k, b) in blocks.iter().enumerate() {
            let blank = matches!(b.kind, BlockKind::Blank { .. });
            let prev_blank = k > 0 && matches!(blocks[k - 1].kind, BlockKind::Blank { .. });
            if k > 0 && !blank && !prev_blank && !self.hidden(src, b) {
                cy += if both_link_defs(&blocks[k - 1], b) { base * 0.15 } else { self.gap_before(b) * 0.8 };
            }
            let (h, fb) = if let BlockKind::Blank { lines, sep } = &b.kind {
                // Empty lines inside a quote / list item (e.g. a new empty line after Enter, or an
                // item whose first line is empty): each is a line the caret can sit on.
                let gap = match self.next_shown(src, blocks, k) {
                    Some(j) if !self.gap_taken(src, blocks, k) => self.gap_before(&blocks[j]) * 0.8,
                    _ => 0.0,
                };
                let lb = blank_block(lines, lx.base, !sep || self.open_line_in(&b.range), gap, base * 1.65, w);
                let fb = lb.targets.first().map(|t| cy + t.y + base * 1.2);
                for t in lb.targets {
                    lx.targets.push(Target { x: x + t.x, y: cy + t.y, ..t });
                }
                (lb.height, fb)
            } else {
                self.layout_block(src, b, x, cy, w, ctx, lx)
            };
            if first.is_none() {
                first = fb;
            }
            cy += h;
        }
        (cy - y, first)
    }

    /// Returns (height, first baseline in block coordinates).
    #[allow(clippy::too_many_arguments)]
    fn layout_block(&mut self, src: &str, b: &Block, x: f32, y: f32, w: f32, ctx: Ctx, lx: &mut Lx) -> (f32, Option<f32>) {
        #[cfg(test)]
        if src[b.range.clone()].contains("LAYOUT-PANIC-TEST") {
            panic!("layout bug (test)");
        }
        let base = self.theme.base_size;
        let rv = lx.rv;
        match &b.kind {
            BlockKind::Paragraph(_) if self.source_view() && lx.own => self.source_line(src, b, x, y, w, lx),
            BlockKind::Paragraph(inl) => {
                // `![[note]]` alone on its line: the note in a box (its source with the caret in it).
                if self.embeds_on && self.embed_depth == 0 && !rv.at(&b.range) {
                    if let Some(target) = crate::embed::embed_target(src, inl) {
                        return self.embed_block(b, target, x, y, w, ctx, lx);
                    }
                }
                // `<video>` / `<audio>` written inline: the host's player in its place (the source
                // with the caret in it).
                if self.attachments_on && self.embed_depth == 0 && lx.own && !rv.at(&b.range) {
                    if let Some((t, k)) = crate::custom::media_element(&src[b.range.clone()]) {
                        let h = self.attachment_frame(&format!("{t}\n{k}"), b.range.start, x, y, w, lx);
                        if h > 0.0 {
                            lx.targets.push(Target { src: lx.rel(&(b.range.start..b.range.start)), x, y, w, h, kind: TargetKind::Line });
                            return (h, Some(y + base * 1.2));
                        }
                    }
                }
                let st = self.body(ctx);
                let mut f = Flat::new(w);
                self.flatten(src, &inl.nodes, &st, SpanState::default(), rv, &mut f);
                f.placeholder(b.range.start);
                let r = self.place(f, &st, w, x, y, lx, true);
                // A link alone on its line the host shows as an attachment (a player, a PDF) below it.
                if self.attachments_on && self.embed_depth == 0 && lx.own {
                    let found = crate::custom::lone_link(src, &self.doc, inl).map(|(t, x)| format!("{t}\n{x}"));
                    if let Some(source) = found {
                        let h = self.attachment_frame(&source, b.range.start, x, y + r.height + base * 0.4, w, lx);
                        if h > 0.0 {
                            return (r.height + base * 0.4 + h, Some(y + r.first_baseline));
                        }
                    }
                }
                (r.height, Some(y + r.first_baseline))
            }
            BlockKind::Heading { level, marker, content, setext } => {
                let scale = self.theme.heading_scale[(*level as usize).clamp(1, 6) - 1];
                let color = if *level == 6 { self.theme.muted } else { ctx.color };
                let st = ParaStyle { size: base * scale, color, bold: true, mono: false, line_height: 1.3, align: ctx.align, dir: Dir::Auto(ctx.rtl) };
                let mut f = Flat::new(w);
                if rv.marks(&b.range) && !setext {
                    f.src(src, marker.clone(), self.marker_span());
                }
                self.flatten(src, &content.nodes, &st, SpanState::default(), rv, &mut f);
                // A setext heading's underline: on its own line below the text, like `## ` before it.
                if rv.marks(&b.range) && *setext {
                    let text_end = content.lines.last().map_or(marker.start, |l| l.end);
                    f.atomic("\n", text_end..marker.start, SpanState::default());
                    f.src(src, marker.clone(), self.marker_span());
                }
                f.placeholder(content.lines.first().map_or(marker.end, |l| l.start));
                let r = self.place(f, &st, w, x, y, lx, true);
                let mut h = r.height;
                if *level <= 2 {
                    h += base * 0.3;
                    lx.items.push(Item::Rect { x, y: y + h, w, h: 1.0, color: self.theme.rule, radius: 0.0 });
                    h += 1.0;
                }
                (h, Some(y + r.first_baseline))
            }
            BlockKind::Code { lang, open, close, body } if self.customs.handles(lang) => {
                self.custom_block(src, b, lang, open, close.as_ref(), body, x, y, w, lx)
            }
            BlockKind::Code { lang, open, close, body } => {
                let pad = base * 0.9;
                let st = ParaStyle { size: base * 0.88, color: ctx.color, bold: false, mono: true, line_height: 1.5, align: Align::None, dir: Dir::Ltr };
                let reveal = rv.at(&b.range);
                let mut lines: Vec<(R, bool)> = Vec::new();
                if reveal {
                    lines.push((open.clone(), true));
                }
                lines.extend(body.iter().map(|l| (l.clone(), false)));
                if reveal {
                    if let Some(c) = close {
                        lines.push((c.clone(), true));
                    }
                }
                self.source_box(src, &lines, lang, open.end, &st, pad, x, y, w, lx)
            }
            BlockKind::FrontMatter { open, body, close } => self.front_matter(src, b, open, body, close, x, y, w, ctx, lx),
            BlockKind::Math { tex, .. } if self.math_collapsed(tex, &b.range) => self.collapsed_block_math(src, b, tex, x, y, w, ctx, lx),
            BlockKind::Math { lines, tex } => {
                let pad = base * 0.3;
                if rv.at(&b.range) {
                    // Source box, rendered preview below.
                    let st = ParaStyle { size: base * 0.88, color: ctx.color, bold: false, mono: true, line_height: 1.5, align: Align::None, dir: Dir::Ltr };
                    let mut f = Flat::default();
                    for (k, l) in lines.iter().enumerate() {
                        if k > 0 {
                            f.atomic("\n", lines[k - 1].end..l.start, SpanState::default());
                        }
                        f.src(src, l.clone(), SpanState::default());
                    }
                    let spad = base * 0.6;
                    let mark = lx.items.len();
                    let r = self.place(f, &st, w - 2.0 * spad, x + spad, y + spad, lx, true);
                    let sh = r.height + 2.0 * spad;
                    lx.items.insert(mark, Item::Rect { x, y, w, h: sh, color: self.theme.code_block_bg, radius: 6.0 });
                    let mut h = sh;
                    if let Ok((_, mb)) = self.math(tex, true, base * 1.15, ctx.color) {
                        h += pad * 2.0;
                        let ox = x + ((w - mb.width) / 2.0).max(0.0);
                        let mark = lx.items.len();
                        for it in &mb.items {
                            lx.items.push(it.translated(ox, y + h));
                        }
                        // A formula wider than the column scrolls sideways.
                        let fh = mb.ascent + mb.descent;
                        h += fh + self.scroll_box(lx, mark, b.range.start, x, y + h, w, fh, mb.width + 2.0);
                    }
                    (h, Some(y + spad + r.first_baseline))
                } else {
                    let caret_at = if lines.len() > 1 { lines[1].start } else { (lines[0].start + 2).min(lines[0].end) };
                    let (h, fb) = match self.math(tex, true, base * 1.15, ctx.color) {
                        Ok((_, mb)) => {
                            let ox = x + ((w - mb.width) / 2.0).max(0.0);
                            let mark = lx.items.len();
                            for it in &mb.items {
                                lx.items.push(it.translated(ox, y + pad));
                            }
                            // A formula wider than the column scrolls sideways.
                            let fh = mb.ascent + mb.descent + 2.0 * pad;
                            let bar = self.scroll_box(lx, mark, b.range.start, x, y, w, fh, mb.width + 2.0);
                            (fh + bar, Some(y + pad + mb.ascent))
                        }
                        Err(msg) => self.error_box(tex, &msg, x, y, w, lx),
                    };
                    let r = lx.rel(&(caret_at..caret_at));
                    lx.targets.push(Target { src: r, x, y, w, h, kind: TargetKind::Line });
                    (h, fb)
                }
            }
            BlockKind::Rule { line } => {
                if rv.at(line) {
                    let st = ParaStyle { size: base, color: self.theme.marker, bold: false, mono: true, line_height: 1.5, align: Align::None, dir: Dir::Ltr };
                    let mut f = Flat::default();
                    f.src(src, line.clone(), SpanState::default());
                    let r = self.place(f, &st, w, x, y, lx, true);
                    (r.height, Some(y + r.first_baseline))
                } else {
                    let h = base * 1.2 + 2.0;
                    lx.items.push(Item::Rect { x, y: y + base * 0.6, w, h: 2.0, color: self.theme.rule, radius: 1.0 });
                    let r = lx.rel(line);
                    lx.targets.push(Target { src: r, x, y, w, h, kind: TargetKind::Line });
                    (h, None)
                }
            }
            BlockKind::Quote { children } => {
                let indent = base * 1.0;
                // Right to left: the bar on the right.
                let rtl = crate::bidi::source_dir(&src[b.range.clone()]).unwrap_or(ctx.rtl);
                let inner = Ctx { color: self.theme.muted, depth: ctx.depth, align: Align::None, rtl };
                let cx = if rtl { x } else { x + indent };
                let (h, fb) = self.layout_blocks(src, children, cx, y, w - indent, inner, lx);
                let bar_x = if rtl { x + w - 3.0 } else { x };
                lx.items.push(Item::Rect { x: bar_x, y, w: 3.0, h, color: self.theme.quote_bar, radius: 1.5 });
                (h, fb)
            }
            BlockKind::Callout { kind, header, title, line, children } => {
                self.callout(src, b.range.start, kind, header, title, line, children, x, y, w, ctx, lx)
            }
            BlockKind::List { ordered, start, items } => self.list(src, *ordered, *start, items, x, y, w, ctx, lx),
            BlockKind::Table { aligns, nowrap, rows } => self.table(src, aligns, nowrap, rows, b.range.start, x, y, w, ctx, lx),
            BlockKind::Blank { .. } => (0.0, None),
            BlockKind::Footnote { label, marker, children } => self.footnote(src, b, label, marker, children, x, y, w, ctx, lx),
            BlockKind::LinkDef { .. } => {
                if !self.editable {
                    return (0.0, None);
                }
                // While editing: the source, small and muted (it is not part of the text read).
                let st = ParaStyle { size: base * 0.85, color: self.theme.muted, bold: false, mono: false, line_height: 1.5, align: Align::None, dir: Dir::Auto(false) };
                let mut f = Flat::new(w);
                f.src(src, b.range.clone(), SpanState::default());
                let r = self.place(f, &st, w, x, y, lx, true);
                (r.height, Some(y + r.first_baseline))
            }
            BlockKind::Html { lines, .. } => self.html_block(src, b, lines, x, y, w, ctx, lx),
            BlockKind::Comment { lines } => {
                if !self.editable {
                    return (0.0, None);
                }
                // While editing: the source, muted (a note to oneself, not part of the text read).
                let st = ParaStyle { size: base * 0.9, color: self.theme.muted, bold: false, mono: false, line_height: 1.5, align: Align::None, dir: Dir::Auto(false) };
                let mut f = Flat::new(w);
                for (k, l) in lines.iter().enumerate() {
                    if k > 0 {
                        f.atomic("\n", lines[k - 1].end..l.start, SpanState::default());
                    }
                    f.src(src, l.clone(), SpanState::default());
                }
                f.placeholder(b.range.start);
                let r = self.place(f, &st, w, x, y, lx, true);
                (r.height, Some(y + r.first_baseline))
            }
        }
    }

    /// `[^1]: text`: the definition in place, muted, its first line starting with the label
    /// raised (the source `[^1]: ` while the caret is in it).
    #[allow(clippy::too_many_arguments)]
    fn footnote(&mut self, src: &str, b: &Block, label: &R, marker: &R, children: &[Block], x: f32, y: f32, w: f32, ctx: Ctx, lx: &mut Lx) -> (f32, Option<f32>) {
        let base = self.theme.base_size;
        let rv = lx.rv;
        let inner = Ctx { color: self.theme.muted, depth: ctx.depth, align: Align::None, rtl: ctx.rtl };
        let st = self.body(inner);
        let mut f = Flat::new(w);
        if rv.marks(&b.range) {
            f.src(src, marker.clone(), self.marker_span());
        } else {
            let tag = SpanState { color: self.theme.link, sup: 1, ..SpanState::default() };
            let l = &src[label.clone()];
            let shown = self.doc_note_number(src, l).map_or_else(|| l.to_string(), |k| k.to_string());
            f.atomic(&format!("{shown} "), marker.clone(), tag);
        }
        let rest = match children.first() {
            Some(Block { kind: BlockKind::Paragraph(inl), .. }) => {
                self.flatten(src, &inl.nodes, &st, SpanState::default(), rv, &mut f);
                &children[1..]
            }
            _ => children,
        };
        let r = self.place(f, &st, w, x, y, lx, true);
        let mut h = r.height;
        if !rest.is_empty() {
            h += base * 0.3;
            let (ch, _) = self.layout_blocks(src, rest, x, y + h, w, inner, lx);
            h += ch;
        }
        (h, Some(y + r.first_baseline))
    }

    /// An embedded note: a box with the note's name on top and its content (the section `#heading`
    /// names) laid out below; only the name while the host has not answered or has no such note.
    /// A click on it puts the caret at the end of the `![[…]]` (showing it); ⌘-click opens the note.
    #[allow(clippy::too_many_arguments)]
    fn embed_block(&mut self, b: &Block, target: &str, x: f32, y: f32, w: f32, ctx: Ctx, lx: &mut Lx) -> (f32, Option<f32>) {
        let base = self.theme.base_size;
        let id = self.embeds.id(target);
        self.block_embeds.push(id);
        let state = self.embeds.state(id).cloned();
        let (pad_x, pad_y, bar) = (base * 0.9, base * 0.6, 3.0);
        let inner_x = x + bar + pad_x;
        let inner_w = (w - bar - 2.0 * pad_x).max(40.0);
        let mark = lx.items.len();
        let (name, fragment) = target.split_once('#').unwrap_or((target, ""));
        let title = if fragment.is_empty() { name.to_string() } else { format!("{name} › {}", fragment.trim_start_matches('^')) };
        let missing = matches!(state, Some(crate::embed::EmbedState::Missing));
        let st = ParaStyle { size: base * 0.8, color: self.theme.muted, bold: true, mono: false, line_height: 1.4, align: Align::None, dir: Dir::Auto(false) };
        let mut f = Flat::new(inner_w);
        f.atomic(&title, 0..0, SpanState { strike: missing, ..SpanState::default() });
        let r = self.place(f, &st, inner_w, inner_x, y + pad_y, lx, false);
        let mut h = pad_y + r.height;
        if let Some(crate::embed::EmbedState::Found(md)) = state {
            let part = crate::embed::section(&md, fragment);
            let doc = self.parse(&part);
            h += base * 0.35;
            let mut sub = Lx::new(0, Reveal { caret: None, markers: lx.rv.markers });
            self.embed_depth += 1;
            let (ch, _) = self.layout_blocks(&part, &doc.blocks, inner_x, y + h, inner_w, ctx, &mut sub);
            self.embed_depth -= 1;
            self.hot_links(&part, &doc, &sub.places, lx);
            lx.links.extend(sub.links);
            lx.items.extend(sub.items);
            lx.paras.extend(sub.paras);
            // The note's text can be selected (aside.rs).
            lx.foreign.push(crate::aside::Foreign { text: part.as_str().into(), places: sub.places, x: inner_x, y: y + h, w: inner_w, h: ch });
            lx.foreign.extend(sub.foreign);
            h += ch;
        }
        h += pad_y;
        lx.items.insert(mark, Item::Rect { x, y, w: bar, h, color: with_alpha(self.theme.accent, 0xA0), radius: 1.5 });
        lx.items.insert(mark, Item::Rect { x, y, w, h, color: self.theme.code_block_bg, radius: 6.0 });
        let at = lx.rel(&(b.range.end..b.range.end));
        lx.targets.push(Target { src: at, x, y, w, h, kind: TargetKind::Line });
        let src = lx.rel(&b.range);
        lx.embeds.push(crate::embed::EmbedBox { x, y, w, h, target: target.to_string(), src });
        (h, Some(y + pad_y + r.first_baseline))
    }

    /// An HTML block: its source with the caret in it; otherwise what it shows, laid out from its
    /// Markdown equivalent (a click on it puts the caret in the source). HTML that shows nothing
    /// (a comment, a lone closing tag) is its source, muted, while editing, and nothing otherwise.
    #[allow(clippy::too_many_arguments)]
    fn html_block(&mut self, src: &str, b: &Block, lines: &[R], x: f32, y: f32, w: f32, ctx: Ctx, lx: &mut Lx) -> (f32, Option<f32>) {
        let base = self.theme.base_size;
        // `<video>` / `<audio>`: the host's player when it takes it as an attachment.
        if self.attachments_on && self.embed_depth == 0 && lx.own && !lx.rv.at(&b.range) {
            if let Some((target, kind)) = crate::custom::media_element(&joined_lines(src, lines)) {
                let h = self.attachment_frame(&format!("{target}\n{kind}"), b.range.start, x, y, w, lx);
                if h > 0.0 {
                    lx.targets.push(Target { src: lx.rel(&(b.range.start..b.range.start)), x, y, w, h, kind: TargetKind::Line });
                    return (h, Some(y + base * 1.2));
                }
            }
        }
        if lx.rv.at(&b.range) {
            let st = ParaStyle { size: base * 0.88, color: ctx.color, bold: false, mono: true, line_height: 1.5, align: Align::None, dir: Dir::Ltr };
            let ls: Vec<(R, bool)> = lines.iter().map(|l| (l.clone(), false)).collect();
            return self.source_box(src, &ls, "html", lines[0].start, &st, base * 0.9, x, y, w, lx);
        }
        // A `<details>`: folded, only its summary, with ▸ (details.rs).
        let details = if lx.own { self.details_state_at(b.range.start) } else { None };
        let mut html = joined_lines(src, lines);
        if details == Some(true) {
            html = crate::details::fold_html(&html);
        }
        let mut md = crate::html_in::html_block_markdown(&html);
        if details == Some(true) {
            md = md.replacen("▾ ", "▸ ", 1);
        }
        if md.trim().is_empty() {
            if !self.editable {
                return (0.0, None);
            }
            let st = ParaStyle { size: base * 0.85, color: self.theme.muted, bold: false, mono: true, line_height: 1.5, align: Align::None, dir: Dir::Ltr };
            let mut f = Flat::new(w);
            for (k, l) in lines.iter().enumerate() {
                if k > 0 {
                    f.atomic("\n", lines[k - 1].end..l.start, SpanState::default());
                }
                f.src(src, l.clone(), SpanState::default());
            }
            f.placeholder(b.range.start);
            let r = self.place(f, &st, w, x, y, lx, true);
            return (r.height, Some(y + r.first_baseline));
        }
        let doc = self.parse(&md);
        let mut sub = Lx::new(0, Reveal { caret: None, markers: lx.rv.markers });
        // `<p align="center">` …: centred (aligned.rs).
        let ctx = match crate::html_in::html_block_align(&html).0 {
            Align::None => ctx,
            a => Ctx { align: a, ..ctx },
        };
        let (h, fb) = self.layout_blocks(&md, &doc.blocks, x, y, w, ctx, &mut sub);
        let h = h.max(base);
        self.hot_links(&md, &doc, &sub.places, lx);
        lx.links.extend(sub.links);
        lx.foreign.push(crate::aside::Foreign { text: md.as_str().into(), places: std::mem::take(&mut sub.places), x, y, w, h });
        lx.foreign.extend(std::mem::take(&mut sub.foreign));
        lx.items.extend(sub.items);
        lx.paras.extend(sub.paras);
        let at = lx.rel(&(b.range.start..b.range.start));
        // The ▸ / ▾ opens and folds it (in a reader the whole summary line does; in an editor a
        // click on the rest of it shows the source).
        if details.is_some() {
            let first = sub.places.iter().min_by(|a, b| a.y.total_cmp(&b.y));
            let (ty, th) = first.map_or((y, base * 1.5), |p| (p.y, p.text_h.max(base)));
            let tw = if self.editable { base * 1.6 } else { w };
            lx.targets.push(Target { src: at.clone(), x: x - 4.0, y: ty - 2.0, w: tw + 4.0, h: th + 4.0, kind: TargetKind::Details });
        }
        lx.targets.push(Target { src: at, x, y, w, h, kind: TargetKind::Line });
        (h, fb)
    }

    /// The links of `text` (another document: an embedded note, an HTML block's Markdown), laid
    /// out into `places`, as hot links of the block: a click on one opens it.
    fn hot_links(&mut self, text: &str, doc: &Doc, places: &[ParaPlace], lx: &mut Lx) {
        for l in crate::links::all_links(text, doc) {
            for place in places {
                let (s, e) = (l.range.start.max(place.src.start), l.range.end.min(place.src.end));
                if s >= e {
                    continue;
                }
                let (d0, d1) = (src_to_disp_clamped(&place.runs, s), src_to_disp_clamped(&place.runs, e));
                let rects = self
                    .with_layout(place, |lay| {
                        let a = Cursor::from_byte_index(lay, d0, Affinity::Downstream);
                        let b = Cursor::from_byte_index(lay, d1, Affinity::Upstream);
                        Selection::new(a, b).geometry(lay)
                    })
                    .unwrap_or_default();
                for (bb, _) in rects {
                    let (x, y, w, h) = (place.x + bb.x0 as f32, place.y + bb.y0 as f32, (bb.x1 - bb.x0) as f32, (bb.y1 - bb.y0) as f32);
                    lx.links.push(crate::links::HotLink { x, y, w, h, kind: l.kind, target: l.target.clone() });
                }
            }
        }
    }

    /// The number footnote `label` is shown with, when laying out the document's own text (an
    /// embedded note or HTML block keeps its labels).
    fn doc_note_number(&self, src: &str, label: &str) -> Option<usize> {
        if src.as_ptr() as usize != self.own_src {
            return None;
        }
        self.doc.note_number(label)
    }

    fn error_box(&mut self, tex: &str, msg: &str, x: f32, y: f32, w: f32, lx: &mut Lx) -> (f32, Option<f32>) {
        let base = self.theme.base_size;
        let pad = base * 0.6;
        let st1 = ParaStyle { size: base * 0.85, color: self.theme.error, bold: false, mono: true, line_height: 1.4, align: Align::None, dir: Dir::Ltr };
        let st2 = ParaStyle { size: base * 0.75, color: self.theme.muted, bold: false, mono: false, line_height: 1.4, align: Align::None, dir: Dir::Auto(false) };
        let mark = lx.items.len();
        let mut f1 = Flat::default();
        f1.atomic(tex, 0..0, SpanState::default());
        let r1 = self.place(f1, &st1, w - 2.0 * pad, x + pad, y + pad, lx, false);
        let mut f2 = Flat::default();
        f2.atomic(&format!("RaTeX: {msg}"), 0..0, SpanState::default());
        let r2 = self.place(f2, &st2, w - 2.0 * pad, x + pad, y + pad + r1.height + 4.0, lx, false);
        let h = r1.height + r2.height + 4.0 + 2.0 * pad;
        lx.items.insert(mark, Item::StrokeRect { x, y, w, h, color: with_alpha(self.theme.error, 0x80), radius: 6.0, width: 1.0 });
        lx.items.insert(mark, Item::Rect { x, y, w, h, color: with_alpha(self.theme.error, 0x14), radius: 6.0 });
        (h, Some(y + pad + r1.first_baseline))
    }

    #[allow(clippy::too_many_arguments)]
    fn callout(
        &mut self,
        src: &str,
        start: usize,
        kind: &str,
        header: &R,
        title: &Inlines,
        line: &R,
        children: &[Block],
        x: f32,
        y: f32,
        w: f32,
        ctx: Ctx,
        lx: &mut Lx,
    ) -> (f32, Option<f32>) {
        let base = self.theme.base_size;
        let color = self.theme.callout_color(kind);
        let (pad_x, pad_y) = (base * 1.0, base * 0.7);
        let rtl = crate::bidi::source_dir(&src[header.start..line.end]).or_else(|| {
            children.iter().find_map(|c| crate::bidi::source_dir(&src[c.range.clone()]))
        });
        let rtl = rtl.unwrap_or(ctx.rtl);
        let ctx = Ctx { rtl, ..ctx };
        let st = ParaStyle { size: base, color, bold: true, mono: false, line_height: 1.5, align: Align::None, dir: Dir::Auto(rtl) };
        let tx = x + pad_x + if rtl { 0.0 } else { 4.0 };
        let tw = w - 2.0 * pad_x - 4.0;
        let rv = lx.rv;
        let mut f = Flat::new(tw);
        // `> [!hide]` (hide.rs): an eye before the title shows / hides the content.
        let hide = self.hide_on && !self.joplin && crate::hide::is_hide(kind) && children.iter().any(|c| !matches!(c.kind, BlockKind::Blank { .. }));
        // `> [!x]-` / `> [!x]+` (callout.rs): folded or open, with an arrow after the title.
        let fold = if lx.own && !hide { self.callout_state_at(start) } else { None };
        let folded = (hide && !self.hide_shown(start)) || fold == Some(true);
        if hide {
            let side = (base * 0.95).round();
            let w = side + (base * 0.5).round();
            let key = {
                let mut hs = FastHasher::default();
                ("eye", folded, side.to_bits(), w.to_bits(), color).hash(&mut hs);
                hs.finish()
            };
            f.clicks.push((f.objs.len(), start..start, TargetKind::Hide));
            f.push_box(BoxObj::Eye { slash: !folded, color, bg: 0 }, key, header.start..header.start, SpanState::default(), w, side, icon_baseline(side, base));
        }
        if rv.marks(line) {
            let title_start = title.lines.first().map_or(header.end, |l| l.start);
            f.src(src, header.start..title_start, self.marker_span());
            self.flatten(src, &title.nodes, &st, SpanState::default(), rv, &mut f);
        } else if title.nodes.is_empty() && hide {
            // Just the eye.
            f.atomic("\u{2026}", header.clone(), SpanState::default());
        } else if title.nodes.is_empty() {
            let mut cs = kind.chars();
            let name: String = cs.next().map(|c| c.to_uppercase().chain(cs).collect()).unwrap_or_default();
            f.atomic(&name, header.clone(), SpanState::default());
        } else {
            self.flatten(src, &title.nodes, &st, SpanState::default(), rv, &mut f);
        }
        // The arrow, unless the line shows its source (the caret on it: the `+` / `-` show).
        if let Some(folded) = fold.filter(|_| !rv.marks(line)) {
            let side = (base * 0.95).round();
            let w = side + (base * 0.6).round();
            let key = {
                let mut hs = FastHasher::default();
                ("chevron", folded, rtl, side.to_bits(), w.to_bits(), color).hash(&mut hs);
                hs.finish()
            };
            f.clicks.push((f.objs.len(), start..start, TargetKind::Callout));
            f.push_box(BoxObj::Chevron { open: !folded, rtl, color }, key, line.end..line.end, SpanState::default(), w, side, icon_baseline(side, base));
        }
        f.placeholder(header.end);
        let mark = lx.items.len();
        let r = self.place(f, &st, tw, tx, y + pad_y, lx, true);
        // In a reader the whole title line folds and opens it (as a `<details>` summary).
        if fold.is_some() && !self.editable {
            let at = lx.rel(&(start..start));
            lx.targets.push(Target { src: at, x: tx - 4.0, y: y + pad_y - 2.0, w: tw + 4.0, h: r.height + 4.0, kind: TargetKind::Callout });
        }
        let mut h = pad_y + r.height;
        if !children.is_empty() && !folded {
            h += base * 0.35;
            let (ch, _) = self.layout_blocks(src, children, tx, y + h, tw, ctx, lx);
            h += ch;
        }
        h += pad_y;
        lx.items.insert(mark, Item::Rect { x: if rtl { x + w - 4.0 } else { x }, y, w: 4.0, h, color, radius: 2.0 });
        lx.items.insert(mark, Item::Rect { x, y, w, h, color: with_alpha(color, 0x1C), radius: 6.0 });
        (h, Some(y + pad_y + r.first_baseline))
    }

    #[allow(clippy::too_many_arguments)]
    fn list(&mut self, src: &str, ordered: bool, start: u64, items: &[ListItem], x: f32, y: f32, w: f32, ctx: Ctx, lx: &mut Lx) -> (f32, Option<f32>) {
        let base = self.theme.base_size;
        let any_task = items.iter().any(|i| i.task.is_some());
        let indent = if self.theme.list_indent > 0.0 {
            self.theme.list_indent
        } else if ordered {
            base * 1.9
        } else if any_task {
            base * 1.7
        } else {
            base * 1.4
        };
        let mut cy = y;
        let mut first = None;
        for (k, item) in items.iter().enumerate() {
            if k > 0 {
                cy += base * 0.3;
            }
            // Each item reads in its own direction: right to left, its marker on the right.
            let rtl = crate::bidi::source_dir(&src[item.content_start.min(item.range.end)..item.range.end]).unwrap_or(ctx.rtl);
            let inner = Ctx { color: ctx.color, depth: ctx.depth + 1, align: Align::None, rtl };
            let tx = if rtl { x } else { x + indent };
            // A marker box `[left, left + width)` measured from the left edge, mirrored for right to left.
            let side = |left: f32, width: f32| if rtl { x + w - (left - x) - width } else { left };
            let (h, fb) = if item.children.is_empty() {
                let mut f = Flat::default();
                f.placeholder(item.content_start);
                let st = self.body(inner);
                let r = self.place(f, &st, w - indent, tx, cy, lx, true);
                (r.height, Some(cy + r.first_baseline))
            } else {
                self.layout_blocks(src, &item.children, tx, cy, w - indent, inner, lx)
            };
            let h = h.max(base * 1.65);
            let baseline = fb.unwrap_or(cy + base * 1.2);
            if first.is_none() {
                first = Some(baseline);
            }
            if let Some((done, boxr)) = &item.task {
                let s = base * 0.95;
                let bx = side(x + indent - s - base * 0.45, s);
                let by = baseline - s * 0.85;
                lx.items.extend(checkbox_items(bx, by, s, *done, self.theme.accent, self.theme.muted));
                let r = lx.rel(boxr);
                lx.targets.push(Target { src: r, x: bx - 3.0, y: by - 3.0, w: s + 6.0, h: s + 6.0, kind: TargetKind::Checkbox });
            } else if ordered {
                let mut f = Flat::default();
                f.atomic(&format!("{}.", start + k as u64), 0..0, SpanState::default());
                // Right to left the number hugs the text on its left (and reads `.1`, as browsers show it).
                let st = ParaStyle { align: if rtl { Align::Left } else { Align::Right }, color: ctx.color, ..self.body(inner) };
                let mark = lx.items.len();
                let mw = indent - base * 0.45;
                let r = self.place(f, &st, mw, 0.0, 0.0, lx, false);
                let dy = baseline - r.first_baseline;
                let dx = side(x, mw);
                for it in lx.items.iter_mut().skip(mark) {
                    *it = it.translated(dx, dy);
                }
            } else {
                let r = base * 0.17;
                let cx = side(x + indent * 0.5, 0.0);
                let cy_dot = baseline - base * 0.33;
                lx.items.push(match ctx.depth % 3 {
                    0 => Item::Rect { x: cx - r, y: cy_dot - r, w: 2.0 * r, h: 2.0 * r, color: ctx.color, radius: r },
                    1 => Item::StrokeRect { x: cx - r, y: cy_dot - r, w: 2.0 * r, h: 2.0 * r, color: ctx.color, radius: r, width: 1.1 },
                    _ => Item::Rect { x: cx - r, y: cy_dot - r, w: 2.0 * r, h: 2.0 * r, color: ctx.color, radius: 0.0 },
                });
            }
            cy += h;
        }
        (cy - y, first)
    }

    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::too_many_arguments)]
    fn table(&mut self, src: &str, aligns: &[Align], nowrap: &[bool], rows: &[Row], at: usize, x: f32, y: f32, w: f32, ctx: Ctx, lx: &mut Lx) -> (f32, Option<f32>) {
        let base = self.theme.base_size;
        let n = aligns.len().max(1);
        let (pad_x, pad_y) = (base * 0.75, base * 0.45);
        let rv = lx.rv;
        // A table whose header reads right to left has its first column on the right (as HTML's
        // `dir="rtl"` table); its cells read in their own direction, by default the table's.
        let rtl = rows
            .first()
            .and_then(|h| h.cells.iter().find_map(|c| crate::bidi::source_dir(&src[c.content.clone()])))
            .unwrap_or(ctx.rtl);
        let ctx = Ctx { rtl, ..ctx };
        let cell_style = |row: usize, col: usize, me: &Self| ParaStyle {
            bold: row == 0,
            line_height: 1.5,
            align: aligns.get(col).copied().unwrap_or(Align::None),
            ..me.body(ctx)
        };
        let empty = Cell { content: 0..0, inlines: Inlines::default(), merge: Merge::No };
        let cell_flat = |me: &mut Self, cell: &Cell, st: &ParaStyle| {
            let mut f = Flat::new(w);
            me.flatten(src, &cell.inlines.nodes, st, SpanState::default(), rv, &mut f);
            f.placeholder(cell.content.start);
            f
        };
        // Merged cells; a `<` / `^` holding the caret is shown as written (it is being typed).
        let caret_cell = rv.caret.and_then(|p| {
            rows.iter().enumerate().find_map(|(r, row)| {
                row.cells.iter().take(n).position(|c| c.merge != Merge::No && c.content.start <= p && p <= c.content.end).map(|c| (r, c))
            })
        });
        let spans = table_spans(rows, n, caret_cell);
        // The cell (row, column) whose area holds each cell.
        let mut owner = vec![vec![(0usize, 0usize); n]; rows.len()];
        for (r, sp) in spans.iter().enumerate() {
            for (c, &(cs, rs)) in sp.iter().enumerate() {
                for row in owner.iter_mut().skip(r).take(rs as usize) {
                    for o in row.iter_mut().skip(c).take(cs as usize) {
                        *o = (r, c);
                    }
                }
            }
        }

        // 1. Column min / max content widths (CSS auto table layout); a merged cell widens the
        // columns it covers evenly when they are too narrow for it.
        let mut col_min = vec![base * 2.0; n];
        let mut col_max = vec![base * 2.0; n];
        let mut wide_cells = Vec::new();
        for (ri, row) in rows.iter().enumerate() {
            for ci in 0..n {
                let cs = spans[ri][ci].0 as usize;
                if cs == 0 {
                    continue;
                }
                let cell = row.cells.get(ci).unwrap_or(&empty);
                let st = cell_style(ri, ci, &*self);
                let f = cell_flat(&mut *self, cell, &st);
                let cw = self.flat_widths(f, &st, lx);
                let (lo, hi) = (cw.min + 2.0 * pad_x, cw.max + 2.0 * pad_x);
                if cs == 1 {
                    col_min[ci] = col_min[ci].max(lo);
                    col_max[ci] = col_max[ci].max(hi);
                } else {
                    wide_cells.push((ci, cs, lo, hi));
                }
            }
        }
        for &(ci, cs, lo, hi) in &wide_cells {
            for (cols, need) in [(&mut col_min, lo), (&mut col_max, hi)] {
                let have: f32 = cols[ci..ci + cs].iter().sum();
                if need > have {
                    cols[ci..ci + cs].iter_mut().for_each(|c| *c += (need - have) / cs as f32);
                }
            }
        }
        for i in 0..n {
            col_max[i] = col_max[i].max(col_min[i]);
            // A column written `:==` / `===` …: its cells on one line (the table scrolls instead).
            if nowrap.get(i).copied().unwrap_or(false) {
                col_min[i] = col_max[i];
            }
        }
        // 2. Distribute the available width. A column is not squeezed below its content or about
        // seven characters (Chinese text could otherwise break after every character); a table
        // that then does not fit scrolls sideways. Only the document's own tables scroll (not
        // those of an embedded note or of HTML): they are squeezed as far as their content allows.
        let scrolls = lx.own && self.embed_depth == 0;
        let sum_max: f32 = col_max.iter().sum();
        let floor = base * 8.0;
        let col_lo: Vec<f32> = (0..n).map(|i| col_min[i].max(col_max[i].min(floor))).collect();
        let between = |lo: &[f32]| -> Vec<f32> {
            let sum_lo: f32 = lo.iter().sum();
            let flex = (sum_max - sum_lo).max(1e-3);
            (0..n).map(|i| lo[i] + (w - sum_lo) * (col_max[i] - lo[i]) / flex).collect()
        };
        let (sum_lo, sum_min): (f32, f32) = (col_lo.iter().sum(), col_min.iter().sum());
        let col_w: Vec<f32> = if sum_max <= w {
            col_max.clone()
        } else if sum_lo < w {
            between(&col_lo)
        } else if scrolls {
            // Once the table scrolls, narrow columns save nothing: each gets up to about ten
            // characters (fewer lines to read in a cell).
            (0..n).map(|i| col_min[i].max(col_max[i].min(base * 12.0))).collect()
        } else if sum_min < w {
            between(&col_min)
        } else {
            col_min.clone()
        };
        let table_w: f32 = col_w.iter().sum();
        let wide = scrolls && table_w > w + 0.5;
        // A narrow screen (a phone held upright): a table that would scroll sideways is shown as
        // cards, one per row, also while it is edited.
        if wide && rows.len() > 1 && self.cards_at(w) {
            return self.table_cards(src, rows, n, &owner, x, y, w, ctx, lx);
        }
        // Left edge of each column, and the table's right edge.
        let mut col_x = Vec::with_capacity(n + 1);
        col_x.push(x);
        for cw in &col_w {
            col_x.push(col_x[col_x.len() - 1] + cw);
        }
        // Right to left: the table against the right edge (a wide one fills the scrolled area from
        // its right end), the columns mirrored. `span(c0, c1)`: left and right edge of columns c0..c1.
        let left = if rtl && !wide { x + (w - table_w).max(0.0) } else { x };
        let span = |c0: usize, c1: usize| -> (f32, f32) {
            if rtl { (left + table_w - (col_x[c1] - x), left + table_w - (col_x[c0] - x)) } else { (col_x[c0], col_x[c1]) }
        };

        // 3. Lay out each row; row height = tallest cell. A cell over several rows makes its
        // last row taller when the rows are too short for it.
        let mark = lx.items.len();
        let mut backgrounds = Vec::new();
        let mut row_y = Vec::with_capacity(rows.len() + 1);
        let mut cy = y;
        let mut first = None;
        let mut tall: Vec<(usize, f32)> = Vec::new();
        for (ri, row) in rows.iter().enumerate() {
            row_y.push(cy);
            let mut row_h: f32 = base * 1.5;
            for ci in 0..n {
                let (cs, rs) = spans[ri][ci];
                if cs == 0 {
                    continue;
                }
                let cell = row.cells.get(ci).unwrap_or(&empty);
                let st = cell_style(ri, ci, &*self);
                let f = cell_flat(&mut *self, cell, &st);
                let (x0, x1) = span(ci, ci + cs as usize);
                let r = self.place(f, &st, x1 - x0 - 2.0 * pad_x, x0 + pad_x, cy + pad_y, lx, ci < row.cells.len());
                if first.is_none() {
                    first = Some(cy + pad_y + r.first_baseline);
                }
                if rs == 1 {
                    row_h = row_h.max(r.height);
                } else {
                    tall.push((ri + rs as usize - 1, cy + r.height + 2.0 * pad_y));
                }
            }
            let mut bottom = cy + row_h + 2.0 * pad_y;
            for &(_, b) in tall.iter().filter(|t| t.0 == ri) {
                bottom = bottom.max(b);
            }
            cy = bottom;
        }
        row_y.push(cy);
        let h = cy - y;
        for (ri, row) in rows.iter().enumerate() {
            for (ci, cell) in row.cells.iter().enumerate().take(n) {
                let (cs, rs) = spans[ri][ci];
                if cs == 0 {
                    continue;
                }
                let ((x0, x1), y0, y1) = (span(ci, ci + cs as usize), row_y[ri], row_y[ri + rs as usize]);
                lx.targets.push(Target { src: lx.rel(&cell.content), x: x0, y: y0, w: x1 - x0, h: y1 - y0, kind: TargetKind::Cell });
            }
        }

        // Header and stripe backgrounds: a merged cell takes its first row's colour.
        backgrounds.push(top_rounded_rect(left, y, table_w, row_y[1] - y, 6.0, self.theme.table_header_bg));
        let mut stripes: Vec<(f32, f32, f32, f32)> = Vec::new();
        for (ri, sp) in spans.iter().enumerate().skip(2).step_by(2) {
            for (ci, &(cs, rs)) in sp.iter().enumerate() {
                if cs == 0 {
                    continue;
                }
                let ((x0, x1), y0, y1) = (span(ci, ci + cs as usize), row_y[ri], row_y[ri + rs as usize]);
                match stripes.last_mut() {
                    Some(l) if l.1 == x0 && l.2 == y0 && l.3 == y1 => l.1 = x1,
                    Some(l) if l.0 == x1 && l.2 == y0 && l.3 == y1 => l.0 = x0,
                    _ => stripes.push((x0, x1, y0, y1)),
                }
            }
        }
        for (x0, x1, y0, y1) in stripes {
            backgrounds.push(Item::Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0, color: self.theme.table_stripe, radius: 0.0 });
        }

        // 4. Grid lines (not through merged cells) and the outer rounded border.
        let line = self.theme.table_border;
        for (ri, ry) in row_y.iter().enumerate().take(rows.len()).skip(1) {
            let mut c = 0;
            while c < n {
                if owner[ri][c].0 != ri {
                    c += 1;
                    continue;
                }
                let c0 = c;
                while c < n && owner[ri][c].0 == ri {
                    c += 1;
                }
                let (x0, x1) = span(c0, c);
                backgrounds.push(Item::Rect { x: x0, y: *ry - 0.5, w: x1 - x0, h: 1.0, color: line, radius: 0.0 });
            }
        }
        for ci in 1..n {
            let mut r = 0;
            while r < rows.len() {
                if owner[r][ci].1 != ci {
                    r += 1;
                    continue;
                }
                let r0 = r;
                while r < rows.len() && owner[r][ci].1 == ci {
                    r += 1;
                }
                let edge = if rtl { span(ci, ci).0 } else { col_x[ci] };
                backgrounds.push(Item::Rect { x: edge - 0.5, y: row_y[r0], w: 1.0, h: row_y[r] - row_y[r0], color: line, radius: 0.0 });
            }
        }
        lx.items.splice(mark..mark, backgrounds);
        lx.items.push(Item::StrokeRect { x: left + 0.5, y: y + 0.5, w: table_w - 1.0, h: h - 1.0, color: line, radius: 6.0, width: 1.0 });
        let bar = if wide { self.scroll_box(lx, mark, at, x, y, w, h, table_w) } else { 0.0 };
        if wide && rtl {
            if let Some(s) = lx.scrolls.last_mut() {
                s.rtl = true;
            }
        }
        (h + bar, first)
    }

    /// Whether a table that does not fit a column `w` wide is shown as cards (`md_set_table_cards`).
    pub(crate) fn cards_at(&self, w: f32) -> bool {
        match self.table_cards {
            1 => w < self.theme.base_size * 28.0,
            2 => true,
            _ => false,
        }
    }

    /// A table as cards, one per body row: the first column's header and cell at the top of the card
    /// (in the header colour, the cell in bold), then every other column as "header  cell" (the
    /// headers in a column of their own, up to about two fifths of the card; under each other when
    /// the card is too narrow). Empty cells are left out; a merged cell shows in each row it covers.
    ///
    /// An editor edits the cards themselves: empty cells are shown too (to be filled in), and the
    /// first card's headers are the header row's cells (the other cards repeat them), so the caret
    /// has a place in every cell. They show whether or not the caret is in the table: a tap moves
    /// nothing.
    #[allow(clippy::too_many_arguments)]
    fn table_cards(&mut self, src: &str, rows: &[Row], n: usize, owner: &[Vec<(usize, usize)>], x: f32, y: f32, w: f32, ctx: Ctx, lx: &mut Lx) -> (f32, Option<f32>) {
        let base = self.theme.base_size;
        let (pad_x, pad_y, field_gap, card_gap, col_gap) = (base * 0.75, base * 0.55, base * 0.35, base * 0.7, base * 0.75);
        let edit = self.editable;
        // Repeated text (headers after the first card, merged cells) never shows its markers.
        let (rv, plain) = (lx.rv, Reveal { caret: None, markers: lx.rv.markers });
        let ctx = Ctx { rtl: false, ..ctx };
        let label_st = ParaStyle { color: self.theme.muted, line_height: 1.5, align: Align::None, ..self.body(ctx) };
        let value_st = ParaStyle { line_height: 1.5, align: Align::None, ..self.body(ctx) };
        let empty = Cell { content: 0..0, inlines: Inlines::default(), merge: Merge::No };
        let flat = |me: &mut Self, cell: &Cell, st: &ParaStyle, own: bool| {
            let mut f = Flat::new(w);
            me.flatten(src, &cell.inlines.nodes, st, SpanState::default(), if own { rv } else { plain }, &mut f);
            f.placeholder(cell.content.start);
            f
        };
        // Column c has a header cell of its own (not joined to the one on its left).
        let own_header = |c: usize| owner[0][c] == (0, c) && c < rows[0].cells.len();
        // The header of column c (a merged header cell: the one it belongs to).
        let header = |c: usize| -> &Cell {
            let (hr, hc) = owner.first().map_or((0, c), |o| o[c]);
            rows.get(hr).and_then(|r| r.cells.get(hc)).unwrap_or(&empty)
        };
        // The header column: as wide as the widest header, up to two fifths of the card.
        let inner = w - 2.0 * pad_x;
        let mut label_w: f32 = 0.0;
        for c in 1..n {
            let f = flat(&mut *self, header(c), &label_st, edit && own_header(c));
            label_w = label_w.max(self.flat_widths(f, &label_st, lx).max);
        }
        if edit {
            // Room for the caret (and a finger) in empty headers.
            label_w = label_w.max(base * 2.0);
        }
        let label_w = label_w.min(inner * 0.4).ceil();
        let stacked = inner - label_w - col_gap < base * 6.0;
        let mut cy = y;
        let mut first = None;
        for r in 1..rows.len() {
            let top = cy;
            let mark = lx.items.len();
            let mut fy = top + pad_y;
            let mut band = None;
            let mut fields = 0;
            for c in 0..n {
                let (or, oc) = owner[r][c];
                // The first card holds the header row's cells while editing.
                let head = edit && r == 1 && own_header(c);
                // Joined to the cell on its left: that cell shows it.
                if oc != c && !head {
                    continue;
                }
                let cell = rows[or].cells.get(oc).unwrap_or(&empty);
                if !edit && src[cell.content.clone()].trim().is_empty() {
                    continue;
                }
                // A merged cell is the source in its first row and column only (the others repeat it).
                let real = oc < rows[or].cells.len();
                let own = real && (or, oc) == (r, c);
                let lf = flat(&mut *self, header(c), &label_st, head);
                let title = fields == 0;
                let vst = if title { ParaStyle { bold: true, ..value_st } } else { value_st };
                let vf = flat(&mut *self, cell, &vst, own);
                // (`lh`: how much of the field's height the header's own cell takes.)
                let (vx, vy, vw, lw, lh, field_h) = if stacked {
                    let l = self.place(lf, &label_st, inner, x + pad_x, fy, lx, head);
                    let vy = fy + l.height;
                    let v = self.place(vf, &vst, inner, x + pad_x, vy, lx, own);
                    first.get_or_insert(fy + l.first_baseline);
                    (x + pad_x, vy, inner, inner, l.height, l.height + v.height)
                } else {
                    let l = self.place(lf, &label_st, label_w, x + pad_x, fy, lx, head);
                    let vx = x + pad_x + label_w + col_gap;
                    let v = self.place(vf, &vst, inner - label_w - col_gap, vx, fy, lx, own);
                    first.get_or_insert(fy + l.first_baseline.min(v.first_baseline));
                    let h = l.height.max(v.height);
                    (vx, fy, inner - label_w - col_gap, label_w, h, h)
                };
                // A press on a header that is only repeated goes to the cell it names; one on a
                // repeated merged cell to where that cell is the source.
                let area = |x: f32, y: f32, w: f32, h: f32, src: R| Target { src, x, y, w, h, kind: TargetKind::Cell };
                if head {
                    lx.targets.push(area(x + pad_x, fy, lw, lh, lx.rel(&rows[0].cells[c].content)));
                }
                if real && head {
                    lx.targets.push(area(vx, vy, vw, fy + field_h - vy, lx.rel(&cell.content)));
                } else if real {
                    lx.targets.push(area(x + pad_x, fy, inner, field_h, lx.rel(&cell.content)));
                }
                fy += field_h;
                if title {
                    // The card's top: the first column, in the header colour, a line under it.
                    fy += pad_y * 0.8;
                    band = Some(fy);
                    fy += pad_y * 0.8;
                } else {
                    fy += field_gap;
                }
                fields += 1;
            }
            if fields == 0 {
                continue;
            }
            // Only the first column: the band is the whole card.
            let bottom = if fields == 1 { band.unwrap_or(fy) } else { fy - field_gap + pad_y };
            let h = bottom - top;
            let mut back = Vec::new();
            if let Some(b) = band {
                let full = b >= bottom - 0.5;
                back.push(if full {
                    Item::Rect { x, y: top, w, h, color: self.theme.table_header_bg, radius: 6.0 }
                } else {
                    top_rounded_rect(x, top, w, b - top, 6.0, self.theme.table_header_bg)
                });
                if !full {
                    back.push(Item::Rect { x, y: b - 0.5, w, h: 1.0, color: self.theme.table_border, radius: 0.0 });
                }
            }
            lx.items.splice(mark..mark, back);
            lx.items.push(Item::StrokeRect { x: x + 0.5, y: top + 0.5, w: w - 1.0, h: h - 1.0, color: self.theme.table_border, radius: 6.0, width: 1.0 });
            cy = bottom + card_gap;
        }
        ((cy - card_gap - y).max(0.0), first)
    }

    /// What was drawn from `mark` on is `content_w` wide, more than the column `w`: when laying
    /// out the document's own text (not an embedded note or HTML), it is clipped to the column and
    /// scrolls sideways (hscroll.rs). Returns the height to add for its scroll bar (0: it fits).
    #[allow(clippy::too_many_arguments)]
    /// A long block formula the host edits (longmath.rs): one line holding the formula as one
    /// piece, so the caret rests before or after it (never in its source); wider than the
    /// column, it scrolls sideways. A formula with an error shows its source in the error colour.
    #[allow(clippy::too_many_arguments)]
    fn collapsed_block_math(&mut self, src: &str, b: &Block, tex: &str, x: f32, y: f32, w: f32, ctx: Ctx, lx: &mut Lx) -> (f32, Option<f32>) {
        let base = self.theme.base_size;
        let pad = base * 0.3;
        let st = ParaStyle { align: Align::Center, dir: Dir::Ltr, ..self.body(ctx) };
        let mut f = Flat::default();
        let (max_w, wide) = match self.math(tex, true, base * 1.15, ctx.color) {
            Ok((key, mb)) => {
                let (mw, mh, ma) = (mb.width, mb.ascent + mb.descent, mb.ascent);
                f.push_box(BoxObj::Math(mb), key, b.range.clone(), SpanState::default(), mw, mh, ma);
                // Room for the caret after it.
                let need = mw + 2.0;
                if need > w { (need, Some(need)) } else { (w, None) }
            }
            Err(_) => {
                let span = SpanState { mono: true, color: self.theme.error, ..SpanState::default() };
                f.atomic(&src[b.range.clone()], b.range.clone(), span);
                (w, None)
            }
        };
        let mark = lx.items.len();
        let r = self.place(f, &st, max_w, x, y + pad, lx, true);
        let h = r.height + 2.0 * pad;
        let bar = match wide {
            Some(cw) => self.scroll_box(lx, mark, b.range.start, x, y, w, h, cw),
            None => 0.0,
        };
        (h + bar, Some(y + pad + r.first_baseline))
    }

    fn scroll_box(&mut self, lx: &mut Lx, mark: usize, at: usize, x: f32, y: f32, w: f32, h: f32, content_w: f32) -> f32 {
        if !lx.own || self.embed_depth > 0 || content_w <= w + 0.5 {
            return 0.0;
        }
        lx.items.insert(mark, Item::Clip { x, y: y - 1.0, w, h: h + 2.0 });
        lx.items.push(Item::Unclip);
        lx.scrolls.push(HScroll { rel: at - lx.base, x, y, w, h, content_w, offset: 0.0, rtl: false });
        crate::hscroll::BAR_GAP
    }

    /// Source lines in a code-coloured box (code blocks; front matter with the caret in it).
    /// `lines`: (range, drawn in the marker colour).
    #[allow(clippy::too_many_arguments)]
    fn source_box(&mut self, src: &str, lines: &[(R, bool)], lang: &str, at: usize, st: &ParaStyle, pad: f32, x: f32, y: f32, w: f32, lx: &mut Lx) -> (f32, Option<f32>) {
        let mut f = Flat::default();
        let marker = self.marker_span();
        // Colour the body lines as one text (block comments and strings span lines).
        let body: Vec<&R> = lines.iter().filter(|(_, fence)| !fence).map(|(l, _)| l).collect();
        let joined = body.iter().map(|l| &src[(*l).clone()]).collect::<Vec<_>>().join("\n");
        let toks = crate::highlight::highlight(lang, &joined);
        let (mut ti, mut off) = (0, 0);
        for (k, (l, fence)) in lines.iter().enumerate() {
            if k > 0 {
                f.atomic("\n", lines[k - 1].0.end..l.start, SpanState::default());
            }
            if *fence {
                f.src(src, l.clone(), marker);
                continue;
            }
            // Joined offsets [off, off + len) are this line.
            let len = l.len();
            let mut p = 0;
            while ti < toks.len() && toks[ti].0.start < off + len {
                let (r, t) = (&toks[ti].0, toks[ti].1);
                let (a, b) = (r.start.max(off) - off, r.end.min(off + len) - off);
                if a > p {
                    f.src(src, l.start + p..l.start + a, SpanState::default());
                }
                if b > a {
                    f.src(src, l.start + a..l.start + b, SpanState { color: self.theme.syntax[t as usize], ..SpanState::default() });
                }
                p = p.max(b);
                if r.end <= off + len {
                    ti += 1;
                } else {
                    break;
                }
            }
            if p < len {
                f.src(src, l.start + p..l.end, SpanState::default());
            }
            off += len + 1;
        }
        f.placeholder(at);
        let mark = lx.items.len();
        let r = self.place(f, st, (w - 2.0 * pad).max(40.0), x + pad, y + pad, lx, true);
        let h = r.height + 2.0 * pad;
        lx.items.insert(mark, Item::Rect { x, y, w, h, color: self.theme.code_block_bg, radius: 6.0 });
        (h, Some(y + pad + r.first_baseline))
    }

    /// A custom block: the rectangle the host draws into (its height as the host reported for
    /// this width; a placeholder until then). With the caret in it, its source above the result,
    /// like a block formula. Clicks on it that the host's view does not take put the caret in it.
    #[allow(clippy::too_many_arguments)]
    fn custom_block(&mut self, src: &str, b: &Block, lang: &str, open: &R, close: Option<&R>, body: &[R], x: f32, y: f32, w: f32, lx: &mut Lx) -> (f32, Option<f32>) {
        let base = self.theme.base_size;
        let source = block_source(src, body);
        let id = self.customs.id(lang, &source, w);
        self.block_customs.push(id);
        let answered = self.customs.get(id).and_then(|e| e.height);
        let reveal = lx.rv.at(&b.range);
        let at = body.first().map_or(open.end, |l| l.start);
        let (mut cy, mut first) = (y, None);
        if reveal {
            let st = ParaStyle { size: base * 0.88, color: self.theme.text, bold: false, mono: true, line_height: 1.5, align: Align::None, dir: Dir::Ltr };
            let mut lines = vec![(open.clone(), true)];
            lines.extend(body.iter().map(|l| (l.clone(), false)));
            if let Some(c) = close {
                lines.push((c.clone(), true));
            }
            let (sh, fb) = self.source_box(src, &lines, "", open.end, &st, base * 0.9, x, y, w, lx);
            cy += sh + base * 0.5;
            first = fb;
        }
        let h = match answered {
            Some(h) => {
                let h = h.max(1.0);
                lx.items.push(Item::Custom { id, x, y: cy, w, h });
                lx.frames.push(CustomFrame { id, x, y: cy, w, h, src: at - lx.base });
                h
            }
            None => {
                let (ph, pad) = (base * 3.0, base * 0.75);
                let mark = lx.items.len();
                let st = ParaStyle { size: base * 0.85, color: self.theme.muted, bold: false, mono: true, line_height: 1.4, align: Align::None, dir: Dir::Ltr };
                let mut f = Flat::default();
                f.atomic(lang, 0..0, SpanState::default());
                self.place(f, &st, w - 2.0 * pad, x + pad, cy + pad, lx, false);
                lx.items.insert(mark, Item::Rect { x, y: cy, w, h: ph, color: self.theme.code_block_bg, radius: 6.0 });
                ph
            }
        };
        if !reveal {
            lx.targets.push(Target { src: lx.rel(&(at..at)), x, y: cy, w, h, kind: TargetKind::Line });
            first = Some(cy + base * 1.2);
        }
        (cy + h - y, first)
    }

    /// A line in source mode (source.rs): as written, coloured by its looks.
    fn source_line(&mut self, src: &str, b: &Block, x: f32, y: f32, w: f32, lx: &mut Lx) -> (f32, Option<f32>) {
        use crate::source::Look;
        let base = self.theme.base_size;
        let size = if self.source_mono { base * 0.92 } else { base };
        let st = ParaStyle { size, color: self.theme.text, bold: false, mono: self.source_mono, line_height: base * 1.65 / size, align: Align::None, dir: Dir::Auto(self.default_rtl) };
        let r = b.range.clone();
        // The last look over each byte wins (inner constructs are listed after outer ones).
        let mut by: Vec<Option<Look>> = vec![None; r.len()];
        for (q, l) in crate::source::on_line(&self.source_spans, &r) {
            for v in &mut by[q.start - r.start..q.end - r.start] {
                *v = Some(l);
            }
        }
        let syn = |t: crate::highlight::Tok| self.theme.syntax[t as usize];
        let look = |l: Option<Look>| -> SpanState {
            use crate::highlight::Tok;
            let th = &self.theme;
            match l {
                None => SpanState::default(),
                Some(Look::Marker) => SpanState { color: th.marker, ..SpanState::default() },
                Some(Look::Heading) => SpanState { bold: true, ..SpanState::default() },
                Some(Look::Strong) => SpanState { bold: true, ..SpanState::default() },
                Some(Look::Emph) => SpanState { italic: true, ..SpanState::default() },
                Some(Look::StrongEmph) => SpanState { bold: true, italic: true, ..SpanState::default() },
                Some(Look::Strike) => SpanState { strike: true, color: th.muted, ..SpanState::default() },
                Some(Look::Highlight) => SpanState { bg: th.highlight_bg, ..SpanState::default() },
                Some(Look::Link) => SpanState { color: th.link, ..SpanState::default() },
                Some(Look::Url) => SpanState { color: th.muted, underline: true, ..SpanState::default() },
                Some(Look::Code) => SpanState { color: syn(Tok::String), ..SpanState::default() },
                Some(Look::Math) => SpanState { color: syn(Tok::Number), ..SpanState::default() },
                Some(Look::ListMarker) | Some(Look::Tag) => SpanState { color: th.accent, ..SpanState::default() },
                Some(Look::Html) => SpanState { color: syn(Tok::Tag), ..SpanState::default() },
                Some(Look::Comment) => SpanState { color: syn(Tok::Comment), ..SpanState::default() },
                Some(Look::Syntax(t)) => SpanState { color: syn(t), ..SpanState::default() },
            }
        };
        let mut f = Flat::new(w);
        let text = &src[r.clone()];
        let mut start = 0;
        for (i, _) in text.char_indices().skip(1).chain(std::iter::once((text.len(), ' '))) {
            if i < text.len() && by[i] == by[start] {
                continue;
            }
            f.src(src, r.start + start..r.start + i, look(by[start]));
            start = i;
        }
        f.placeholder(r.start);
        let res = self.place(f, &st, w, x, y, lx, true);
        (res.height, Some(y + res.first_baseline))
    }

    /// What a source line's looks depend on (part of its cache key).
    fn source_sig(&self, r: &R) -> u64 {
        let mut h = FastHasher::default();
        for (q, l) in crate::source::on_line(&self.source_spans, r) {
            (q.start - r.start, q.end - r.start, l).hash(&mut h);
        }
        h.finish()
    }

    /// An attachment's rectangle (custom.rs `ATTACHMENT`) at (x, y): its height, 0 while the host has
    /// not answered or does not show it.
    fn attachment_frame(&mut self, source: &str, at: usize, x: f32, y: f32, w: f32, lx: &mut Lx) -> f32 {
        let id = self.customs.id(crate::custom::ATTACHMENT, source, w);
        self.block_customs.push(id);
        match self.customs.get(id).and_then(|e| e.height) {
            Some(h) if h > 0.0 => {
                lx.items.push(Item::Custom { id, x, y, w, h });
                lx.frames.push(CustomFrame { id, x, y, w, h, src: at - lx.base });
                h
            }
            _ => 0.0,
        }
    }

    /// Turns attachments on or off (see `attachments_on`); lays out again.
    pub fn set_attachments(&mut self, on: bool) {
        if self.attachments_on != on {
            self.attachments_on = on;
            self.theme_version += 1;
            self.relayout();
        }
    }

    /// Custom blocks on screen, in document coordinates (for the host to place its views).
    pub fn custom_frames(&self) -> Vec<CustomFrame> {
        let mut out = Vec::new();
        for p in &self.placed {
            for f in &p.block.frames {
                out.push(CustomFrame { x: f.x + self.content_x, y: f.y + p.y, src: f.src + p.src.start, ..f.clone() });
            }
        }
        out
    }

    /// YAML front matter: with the caret in it, its source (like a code block); otherwise a
    /// properties panel, one row per key (Obsidian). Clicking the panel puts the caret in it.
    #[allow(clippy::too_many_arguments)]
    fn front_matter(&mut self, src: &str, b: &Block, open: &R, body: &[R], close: &R, x: f32, y: f32, w: f32, ctx: Ctx, lx: &mut Lx) -> (f32, Option<f32>) {
        use crate::properties::button;
        let base = self.theme.base_size;
        let rows = crate::properties::rows(src, body);
        let collapsed = self.properties_collapsed;
        // A caret in a value edits it in the panel; anywhere else in the block opens the YAML.
        let in_value = lx.rv.caret.is_some_and(|c| !collapsed && rows.iter().any(|r| r.value_src.as_ref().is_some_and(|v| v.start <= c && c <= v.end)));
        if lx.rv.at(&b.range) && !in_value {
            let st = ParaStyle { size: base * 0.88, color: ctx.color, bold: false, mono: true, line_height: 1.5, align: Align::None, dir: Dir::Ltr };
            let mut lines = vec![(open.clone(), true)];
            lines.extend(body.iter().map(|l| (l.clone(), false)));
            lines.push((close.clone(), true));
            return self.source_box(src, &lines, "yaml", open.end, &st, base * 0.9, x, y, w, lx);
        }
        let editable = self.editable;
        let (pad, gap, row_gap) = (base * 0.7, base * 1.2, base * 0.35);
        let icon = base * 0.62;
        let key_st = ParaStyle { size: base * 0.88, color: self.theme.muted, bold: false, mono: false, line_height: 1.45, align: Align::None, dir: Dir::Auto(false) };
        let val_st = ParaStyle { color: ctx.color, ..key_st };
        let flat = |t: &str| {
            let mut f = Flat::default();
            f.atomic(if t.is_empty() { " " } else { t }, 0..0, SpanState::default());
            f
        };
        let mark = lx.items.len();
        let mut cy = y + pad;
        cy += self.properties_header(x + pad, cy, w - 2.0 * pad, ctx, editable, false, collapsed, lx);
        let mut first = Some(y + pad + base);
        if !collapsed && !rows.is_empty() {
            cy += row_gap * 1.5;
            lx.items.push(Item::Rect { x: x + pad, y: cy - row_gap * 0.75, w: w - 2.0 * pad, h: 1.0, color: self.theme.rule, radius: 0.0 });
            let mut key_w: f32 = 0.0;
            for r in &rows {
                key_w = key_w.max(self.flat_widths(flat(&r.key), &key_st, lx).max);
            }
            let key_w = key_w.min((w - 2.0 * pad) * 0.35);
            let del_w = if editable { icon + gap * 0.5 } else { 0.0 };
            let val_w = (w - 2.0 * pad - key_w - gap - del_w).max(40.0);
            let vx = x + pad + key_w + gap;
            for (i, r) in rows.iter().enumerate() {
                let rk = self.place(flat(&r.key), &key_st, key_w, x + pad, cy, lx, false);
                // Single-line values are edited right here: their text maps to the source.
                let rv = match (&r.value_src, editable) {
                    (Some(v), true) => {
                        let mut f = Flat::default();
                        f.src(src, v.clone(), SpanState::default());
                        f.placeholder(v.start);
                        self.place(f, &val_st, val_w, vx, cy, lx, true)
                    }
                    _ => self.place(flat(&r.value), &val_st, val_w, vx, cy, lx, false),
                };
                let row_h = rk.height.max(rv.height);
                // The key opens the YAML at this row.
                lx.targets.push(Target { src: lx.rel(&(r.lines.start..r.lines.start)), x: x + pad, y: cy, w: key_w + gap * 0.5, h: row_h, kind: TargetKind::Line });
                if editable {
                    let (bx, by) = (x + w - pad - icon, cy + (row_h - icon) / 2.0);
                    let k = icon * 0.3;
                    for (x0, y0, x1, y1) in [(bx + k, by + k, bx + icon - k, by + icon - k), (bx + icon - k, by + k, bx + k, by + icon - k)] {
                        lx.items.push(Item::Line { x0, y0, x1, y1, color: self.theme.muted, width: 1.3 });
                    }
                    lx.targets.push(Target { src: 0..0, x: bx - 4.0, y: by - 4.0, w: icon + 8.0, h: icon + 8.0, kind: TargetKind::Button(button::DELETE + i as u32) });
                }
                cy += row_h + row_gap;
            }
            cy -= row_gap;
            first = rows.first().map(|_| y + pad + base);
        }
        let h = cy + pad - y;
        lx.items.insert(mark, Item::Rect { x, y, w, h, color: self.theme.code_block_bg, radius: 6.0 });
        // Elsewhere on the panel: the YAML at its first line.
        let at = body.first().map_or(close.start, |l| l.start);
        lx.targets.push(Target { src: lx.rel(&(at..at)), x, y, w, h, kind: TargetKind::Line });
        (h, first)
    }

    /// The panel's header row: disclosure triangle (unless `no_toggle`), label, add button (when
    /// `editable`). Returns its height.
    #[allow(clippy::too_many_arguments)]
    fn properties_header(&mut self, x: f32, y: f32, w: f32, ctx: Ctx, editable: bool, no_toggle: bool, collapsed: bool, lx: &mut Lx) -> f32 {
        use crate::properties::button;
        let base = self.theme.base_size;
        let icon = base * 0.62;
        let st = ParaStyle { size: base * 0.88, color: ctx.color, bold: true, mono: false, line_height: 1.45, align: Align::None, dir: Dir::Auto(false) };
        let mut f = Flat::default();
        let label = self.properties_label.clone();
        f.atomic(&label, 0..0, SpanState::default());
        let (pad_x, pad_y) = if no_toggle { (base * 0.7, base * 0.7) } else { (0.0, 0.0) };
        let lx0 = x + pad_x + if no_toggle { 0.0 } else { icon + base * 0.4 };
        let r = self.place(f, &st, (w - 2.0 * pad_x - icon * 3.0).max(40.0), lx0, y + pad_y, lx, false);
        let mid = y + pad_y + r.height / 2.0;
        let muted = self.theme.muted;
        if !no_toggle {
            let (tx, ty, s) = (x, mid - icon / 2.0, icon);
            let ops = if collapsed {
                vec![PathOp::Move(tx + s * 0.25, ty + s * 0.1), PathOp::Line(tx + s * 0.85, ty + s * 0.5), PathOp::Line(tx + s * 0.25, ty + s * 0.9), PathOp::Close]
            } else {
                vec![PathOp::Move(tx + s * 0.1, ty + s * 0.25), PathOp::Line(tx + s * 0.9, ty + s * 0.25), PathOp::Line(tx + s * 0.5, ty + s * 0.85), PathOp::Close]
            };
            lx.items.push(Item::Path { ops, color: muted, fill: true, width: 0.0 });
            lx.targets.push(Target { src: 0..0, x: x - 4.0, y: y - 4.0, w: (lx0 - x) + r.height * 4.0, h: r.height + 8.0, kind: TargetKind::Button(button::TOGGLE) });
        }
        if editable {
            let (bx, by) = (x + w - pad_x - icon, mid - icon / 2.0);
            lx.items.push(Item::Rect { x: bx, y: by + icon / 2.0 - 0.65, w: icon, h: 1.3, color: muted, radius: 0.0 });
            lx.items.push(Item::Rect { x: bx + icon / 2.0 - 0.65, y: by, w: 1.3, h: icon, color: muted, radius: 0.0 });
            lx.targets.push(Target { src: 0..0, x: bx - 6.0, y: by - 6.0, w: icon + 12.0, h: icon + 12.0, kind: TargetKind::Button(button::ADD) });
        }
        r.height
    }

    /// The panel button at document point (x, y), if any.
    /// Whether a press at (x, y) works something drawn there (a fold arrow or the ⋯ of a folded
    /// heading, the ▸ of a `<details>` or a foldable callout, the eye of hidden content, a button of
    /// the properties panel, a checkbox of an editor) rather than placing the caret.
    pub fn control_at(&mut self, x: f32, y: f32) -> bool {
        self.fold_target_at(x, y).is_some()
            || self.details_at(x, y).is_some()
            || self.callout_at(x, y).is_some()
            || self.hide_at(x, y).is_some()
            || self.button_at(x, y).is_some()
            || (self.editable && self.hit_at(x, y).2.is_some())
    }

    pub(crate) fn button_at(&self, x: f32, y: f32) -> Option<u32> {
        let px = x - self.content_x;
        let hit = |t: &Target, py: f32| match t.kind {
            TargetKind::Button(code) if px >= t.x && px <= t.x + t.w && py >= t.y && py <= t.y + t.h => Some(code),
            _ => None,
        };
        if let Some((_, _, targets)) = &self.bar {
            if let Some(c) = targets.iter().find_map(|t| hit(t, y - self.bar_y)) {
                return Some(c);
            }
        }
        let i = self.placed.partition_point(|b| b.y + b.block.height < y);
        let p = self.placed.get(i)?;
        p.block.targets.iter().find_map(|t| hit(t, y - p.y))
    }

    // -----------------------------------------------------------------------
    // Paragraphs
    // -----------------------------------------------------------------------

    fn math(&mut self, tex: &str, display: bool, size: f32, color: u32) -> Result<(u64, Arc<MathBox>), String> {
        let key = {
            let mut h = FastHasher::default();
            tex.hash(&mut h);
            display.hash(&mut h);
            size.to_bits().hash(&mut h);
            color.hash(&mut h);
            h.finish()
        };
        if let Some(r) = self.math_cache.get(&key) {
            return r.clone().map(|m| (key, m));
        }
        self.stats.maths_typeset += 1;
        let body = self.theme.body_family.clone();
        let r = typeset(tex, display, size, color, &mut self.fonts, &mut self.math_fonts, &mut self.fcx, &body).map(Arc::new);
        self.math_cache.insert(key, r.clone());
        r.map(|m| (key, m))
    }

    fn flatten(&mut self, src: &str, nodes: &[Inline], st: &ParaStyle, span: SpanState, rv: Reveal, f: &mut Flat) {
        let marker = SpanState { color: self.theme.marker, ..span };
        for (k, n) in nodes.iter().enumerate() {
            let r = n.range.clone();
            match &n.kind {
                InlineKind::Image { alt, src: dest, size } => {
                    self.image(src, r, alt.clone(), dest.clone(), *size, alone_on_line(nodes, k), span, rv, f);
                }
                InlineKind::FootnoteRef { label } => {
                    let note = SpanState { color: self.theme.link, ..span };
                    if rv.marks(&r) {
                        f.src(src, r.start..label.start, marker);
                        f.src(src, label.clone(), note);
                        f.src(src, label.end..r.end, marker);
                    } else {
                        // Numbered in the order of reference (not as labelled: `[^note]` → 2).
                        match self.doc_note_number(src, &src[label.clone()]) {
                            Some(k) => f.atomic(&k.to_string(), label.clone(), SpanState { sup: 1, ..note }),
                            None => f.src(src, label.clone(), SpanState { sup: 1, ..note }),
                        }
                    }
                }
                InlineKind::Comment => {
                    if rv.marks(&r) {
                        f.src(src, r, marker);
                    }
                }
                // An Obsidian tag: a pill in the accent colour (its `#` stays).
                // `||hidden||` (hide.rs): an eye in a pill until shown; shown, an eye struck through
                // (to hide it again) before the text, lightly tinted. Its source while the caret is at it.
                InlineKind::Spoiler { marker: m, children } => {
                    let m = *m;
                    if rv.marks(&r) {
                        f.src(src, r.start..r.start + m, marker);
                        self.flatten(src, children, st, span, rv, f);
                        f.src(src, r.end - m..r.end, marker);
                    } else {
                        let shown = self.hide_shown(r.start);
                        let side = (st.size * 0.9).round();
                        let color = self.theme.muted;
                        let (w, h, bg) = if shown { (side + (st.size * 0.25).round(), side, 0) } else { ((side * 2.2).round(), (side * 1.1).round(), with_alpha(color, if self.theme.dark { 0x40 } else { 0x26 })) };
                        let key = {
                            let mut hs = FastHasher::default();
                            ("eye", shown, w.to_bits(), h.to_bits(), color, bg).hash(&mut hs);
                            hs.finish()
                        };
                        f.clicks.push((f.objs.len(), r.start..r.start, TargetKind::Hide));
                        let at = if shown { r.start..r.start + m } else { r.clone() };
                        f.push_box(BoxObj::Eye { slash: shown, color, bg }, key, at, span, w, h, icon_baseline(h, st.size));
                        if shown {
                            let tint = SpanState { bg: with_alpha(self.theme.accent, if self.theme.dark { 0x30 } else { 0x1A }), ..span };
                            self.flatten(src, children, st, tint, rv, f);
                        }
                    }
                }
                // A checkbox of its own (a table cell, a paragraph): the task box, inline. Its
                // source while the caret is at it.
                InlineKind::Checkbox { checked } => {
                    if rv.marks(&r) {
                        f.src(src, r, marker);
                    } else {
                        let side = (st.size * 0.9).round();
                        let pad = (st.size * 0.12).round();
                        let (accent, muted) = (self.theme.accent, self.theme.muted);
                        let key = {
                            let mut h = FastHasher::default();
                            ("checkbox", *checked, side.to_bits(), pad.to_bits(), accent, muted).hash(&mut h);
                            h.finish()
                        };
                        f.clicks.push((f.objs.len(), r.clone(), TargetKind::Checkbox));
                        f.push_box(BoxObj::Checkbox { checked: *checked, accent, muted }, key, r, span, side + 2.0 * pad, side, side * 0.85);
                    }
                }
                InlineKind::Tag => {
                    let bg = with_alpha(self.theme.accent, if self.theme.dark { 0x38 } else { 0x1E });
                    f.src(src, r, SpanState { color: self.theme.accent, bg, word: true, ..span });
                }
                InlineKind::Html { tag, open, close, children } => {
                    let alone = alone_on_line(nodes, k);
                    self.inline_html(src, r, *tag, open, close.as_ref(), children, alone, st, span, rv, f);
                }
                InlineKind::Text => f.src(src, r, span),
                InlineKind::Escape => {
                    if rv.marks(&r) {
                        f.src(src, r.start..r.start + 1, marker);
                    }
                    f.src(src, r.start + 1..r.end, span);
                }
                // Obsidian-style: a source line break inside a paragraph is a line break.
                InlineKind::SoftBreak => f.atomic("\n", r, span),
                InlineKind::HardBreak => {
                    let nl = r.start + src[r.clone()].find('\n').unwrap_or(0);
                    if rv.marks(&r) {
                        f.src(src, r.start..nl, marker);
                    }
                    f.atomic("\n", nl..r.end, span);
                }
                InlineKind::Code { inner } => {
                    let mono = SpanState { mono: true, bg: self.theme.code_bg, ..span };
                    if rv.marks(&r) {
                        let m = SpanState { mono: true, ..marker };
                        f.src(src, r.start..inner.start, m);
                        f.src(src, inner.clone(), mono);
                        f.src(src, inner.end..r.end, m);
                    } else {
                        f.src(src, inner.clone(), mono);
                    }
                }
                InlineKind::Math { inner } => {
                    let color = if span.color != 0 { span.color } else { st.color };
                    // A long formula the host edits: drawn even with the caret at it (longmath.rs).
                    let collapsed = self.math_collapsed(&src[inner.clone()], &r);
                    if rv.at(&r) && !collapsed {
                        f.src(src, r, SpanState { mono: true, color: self.theme.accent, ..span });
                    } else {
                        match self.math(&src[inner.clone()], false, st.size * 1.1, color) {
                            Ok((key, mb)) => {
                                let (w, h, a) = (mb.width, mb.ascent + mb.descent, mb.ascent);
                                f.push_box(BoxObj::Math(mb), key, r, span, w, h, a);
                            }
                            // Collapsed, its source is one piece the caret steps over.
                            Err(_) if collapsed => f.atomic(&src[r.clone()], r, SpanState { mono: true, color: self.theme.error, ..span }),
                            Err(_) => f.src(src, r, SpanState { mono: true, color: self.theme.error, ..span }),
                        }
                    }
                }
                InlineKind::Delim { kind, marker: m, children } => {
                    let inner = match kind {
                        DelimKind::Strong => SpanState { bold: true, ..span },
                        DelimKind::Emph => SpanState { italic: true, ..span },
                        DelimKind::StrongEmph => SpanState { bold: true, italic: true, ..span },
                        DelimKind::Strike => SpanState { strike: true, ..span },
                        DelimKind::Highlight => SpanState { bg: self.theme.highlight_bg, ..span },
                    };
                    if rv.marks(&r) {
                        f.src(src, r.start..r.start + m, marker);
                        self.flatten(src, children, st, inner, rv, f);
                        f.src(src, r.end - m..r.end, marker);
                    } else {
                        self.flatten(src, children, st, inner, rv, f);
                    }
                }
                InlineKind::Link { text, children } => {
                    let dest = crate::links::link_dest(src, &self.doc, &r, text);
                    let exists = self.link_info_icon(dest.map(|d| &src[d]), r.start, st, span, f);
                    let link = SpanState { color: if exists { self.theme.link } else { self.theme.muted }, underline: true, ..span };
                    if rv.marks(&r) {
                        f.src(src, r.start..text.start, marker);
                        self.flatten(src, children, st, link, rv, f);
                        let expanded = self.ed.expanded.clone();
                        match collapsible_url(src, &r, text).filter(|p| self.collapsing_urls() && expanded.as_ref() != Some(p)) {
                            // `(address "title")` as one link icon (the caret steps over it).
                            Some(p) => {
                                f.src(src, text.end..p.start, marker);
                                let side = (st.size * 0.9).round();
                                let w = side + (st.size * 0.2).round();
                                let key = {
                                    let mut h = FastHasher::default();
                                    ("link icon", side.to_bits(), w.to_bits(), link.color).hash(&mut h);
                                    h.finish()
                                };
                                f.push_box(BoxObj::LinkIcon(link.color), key, p, span, w, side, icon_baseline(side, st.size));
                            }
                            None => f.src(src, text.end..r.end, marker),
                        }
                    } else {
                        self.flatten(src, children, st, link, rv, f);
                    }
                }
                InlineKind::AutoLink { url } => {
                    // `<address>` is described by the host too (a bare address is not).
                    let bracketed = url.start > r.start && src[r.clone()].starts_with('<');
                    let exists = !bracketed || self.link_info_icon(Some(&src[url.clone()]), r.start, st, span, f);
                    let link = SpanState { color: if exists { self.theme.link } else { self.theme.muted }, underline: true, ..span };
                    if rv.marks(&r) {
                        f.src(src, r.start..url.start, marker);
                        f.src(src, url.clone(), link);
                        f.src(src, url.end..r.end, marker);
                    } else if let Some(shown) = (!rv.at(&r)).then(|| crate::parse::display_url(&src[url.clone()])).flatten() {
                        // `%E7%8E%8B` shows as 王 (as written while the caret is in it).
                        f.atomic(&shown, url.clone(), link);
                    } else {
                        f.src(src, url.clone(), link);
                    }
                }
                // `&nbsp;`, `&lt;` …: the character (as written while the caret is on it).
                InlineKind::Entity => match crate::parse::entity_text(&src[r.clone()]).filter(|_| !rv.marks(&r)) {
                    Some(t) => f.atomic(&t, r, span),
                    None => {
                        let st = if rv.marks(&r) { marker } else { span };
                        f.src(src, r, st)
                    }
                },
                InlineKind::Wiki { display } => {
                    // The host may say the target is missing (grey) and what to show for it.
                    let id = self.wikis.id(crate::wiki::wiki_target(&src[r.clone()]));
                    self.block_wikis.push(id);
                    let (exists, shown) = match self.wikis.state(id) {
                        Some(crate::wiki::WikiState::Resolved { exists, display: d, .. }) => (*exists, d.clone()),
                        _ => (true, None),
                    };
                    let link = SpanState { color: if exists { self.theme.link } else { self.theme.muted }, ..span };
                    let aliased = src[r.clone()].contains('|');
                    if rv.marks(&r) {
                        f.src(src, r.start..display.start, marker);
                        f.src(src, display.clone(), link);
                        f.src(src, display.end..r.end, marker);
                    } else if let (Some(text), false) = (shown, aliased) {
                        f.atomic(&text, display.clone(), link);
                    } else {
                        f.src(src, display.clone(), link);
                    }
                }
            }
        }
    }

    /// Asks the host about a link's `address` (linkinfo.rs) and, when it answered with an icon,
    /// puts the icon's square before the link (at source offset `at`, standing for no source).
    /// Whether the target exists (false: drawn grey).
    fn link_info_icon(&mut self, address: Option<&str>, at: usize, st: &ParaStyle, span: SpanState, f: &mut Flat) -> bool {
        let Some(address) = address.filter(|a| self.link_infos.on && !a.is_empty()) else { return true };
        let id = self.link_infos.id(address);
        self.block_link_infos.push(id);
        let Some(crate::linkinfo::LinkInfoState::Resolved { exists, icon, .. }) = self.link_infos.state(id) else { return true };
        let (exists, icon) = (*exists, *icon);
        if icon {
            let side = (st.size * 0.9).round();
            let w = side + (st.size * 0.25).round();
            let color = if exists { self.theme.link } else { self.theme.muted };
            let key = {
                let mut h = FastHasher::default();
                ("host icon", id, side.to_bits(), w.to_bits(), color).hash(&mut h);
                h.finish()
            };
            f.push_box(BoxObj::HostIcon { id, color }, key, at..at, span, w, side, icon_baseline(side, st.size));
        }
        exists
    }

    /// An inline HTML element: `<br>` a line break, `<img>` a picture, the others their style
    /// (tags hidden like markers).
    #[allow(clippy::too_many_arguments)]
    fn inline_html(&mut self, src: &str, r: R, tag: HtmlTag, open: &R, close: Option<&R>, children: &[Inline], alone: bool, st: &ParaStyle, span: SpanState, rv: Reveal, f: &mut Flat) {
        let marker = SpanState { color: self.theme.marker, ..span };
        let scan = || crate::html_in::scan_tag(src, open.start);
        let inner = match tag {
            HtmlTag::Br => {
                if rv.marks(&r) {
                    f.src(src, r.clone(), marker);
                    f.atomic("\n", r.end..r.end, span);
                } else {
                    f.atomic("\n", r, span);
                }
                return;
            }
            HtmlTag::Img => {
                let Some(t) = scan() else { return f.src(src, r, span) };
                let Some(dest) = t.attr(src, "src").filter(|d| !src[d.clone()].trim().is_empty()) else { return f.src(src, r, marker) };
                let alt = t.attr(src, "alt").unwrap_or(r.end..r.end);
                let px = |name: &str| t.attr(src, name).and_then(|v| src[v].trim().trim_end_matches("px").parse::<u32>().ok()).unwrap_or(0);
                let size = (px("width"), px("height"));
                return self.image(src, r, alt, dest, size, alone, span, rv, f);
            }
            HtmlTag::Bold => SpanState { bold: true, ..span },
            HtmlTag::Italic => SpanState { italic: true, ..span },
            HtmlTag::Underline => SpanState { underline: true, ..span },
            HtmlTag::Strike => SpanState { strike: true, ..span },
            HtmlTag::Mark => SpanState { bg: self.theme.highlight_bg, ..span },
            HtmlTag::Code | HtmlTag::Kbd => SpanState { mono: true, bg: self.theme.code_bg, ..span },
            HtmlTag::Sup => SpanState { sup: 1, ..span },
            HtmlTag::Sub => SpanState { sup: -1, ..span },
            HtmlTag::Small => span,
            HtmlTag::Link => SpanState { color: self.theme.link, underline: true, ..span },
            HtmlTag::Span => {
                let color = scan().and_then(|t| {
                    let from_style = t.attr(src, "style").and_then(|v| {
                        src[v].split(';').find_map(|d| d.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case("color")).map(|(_, c)| c.trim().to_string()))
                    });
                    from_style.or_else(|| t.attr(src, "color").map(|v| src[v].to_string()))
                });
                match color.and_then(|c| crate::html_in::css_color(&c)) {
                    Some(c) => SpanState { color: c, ..span },
                    None => span,
                }
            }
        };
        let close = close.cloned().unwrap_or(r.end..r.end);
        if rv.marks(&r) {
            f.src(src, open.clone(), marker);
            self.flatten(src, children, st, inner, rv, f);
            f.src(src, close, marker);
        } else {
            self.flatten(src, children, st, inner, rv, f);
        }
    }

    /// An image: the picture as an inline box (bottom on the baseline), or while it is not loaded
    /// / cannot be, a placeholder with its alternative text. With the caret in it the source is
    /// shown too, and for an image alone on its line the picture goes on the line below the source
    /// (Obsidian); the picture then stands for no source, so the caret only moves through the text.
    #[allow(clippy::too_many_arguments)]
    fn image(&mut self, src: &str, r: R, alt: R, dest: R, size: (u32, u32), alone: bool, span: SpanState, rv: Reveal, f: &mut Flat) {
        let url = &src[dest.clone()];
        let id = self.images.id(url);
        self.block_images.push(id);
        let state = self.images.state(id);
        let reveal = rv.at(&r);
        let whole = src[r.clone()].to_string();
        let at = if reveal {
            let marker = SpanState { color: self.theme.marker, ..span };
            let (a0, a1) = if r.start <= alt.start && alt.end <= r.end { (alt.start, alt.end) } else { (r.end, r.end) };
            f.src(src, r.start..a0, marker);
            f.src(src, a0..a1, span);
            f.src(src, a1..r.end, marker);
            if !matches!(state, ImageState::Ready(..)) {
                return;
            }
            if alone {
                f.atomic("\n", r.end..r.end, span);
            }
            r.end..r.end
        } else {
            r
        };
        match state {
            ImageState::Ready(nw, nh) => {
                let (w, h) = display_size((nw, nh), size, f.max_w);
                let key = {
                    let mut hs = FastHasher::default();
                    ("image", id, w.to_bits(), h.to_bits()).hash(&mut hs);
                    hs.finish()
                };
                f.push_box(BoxObj::Image(id), key, at, span, w, h, h);
            }
            ImageState::Pending | ImageState::Failed => {
                let label = placeholder_label(&src[alt], url, &whole);
                let chip = SpanState { color: self.theme.muted, bg: self.theme.code_bg, ..span };
                f.atomic(&label, at, chip);
            }
        }
    }

    fn flat_key(&self, f: &Flat, st: &ParaStyle) -> u64 {
        let mut h = FastHasher::default();
        f.text.hash(&mut h);
        f.spans.hash(&mut h);
        f.box_keys.hash(&mut h);
        st.hash_into(&mut h);
        self.theme_version.hash(&mut h);
        h.finish()
    }

    /// Makes sure the shaped layout for `f` is in the cache; returns its key.
    fn ensure_layout(&mut self, f: &Flat, st: &ParaStyle) -> u64 {
        let key = self.flat_key(f, st);
        if let Some(e) = self.para_cache.get_mut(&key) {
            if e.used != self.generation {
                e.used = self.generation;
                self.stats.paras_rebroken += 1;
            }
            return key;
        }
        self.stats.paras_shaped += 1;
        let (body, mono) = (crate::fonts::with_symbols(&self.theme.body_family), crate::fonts::with_symbols(&self.theme.mono_family));
        let text = &f.text;
        let mut b = self.lcx.ranged_builder(&mut self.fcx, text, 1.0, false);
        b.set_base_direction(match st.dir {
            Dir::Ltr => BaseDirection::Ltr,
            Dir::Auto(rtl) => match crate::bidi::first_strong(text).unwrap_or(rtl) {
                true => BaseDirection::Rtl,
                false => BaseDirection::Ltr,
            },
        });
        if !f.boxes.is_empty() {
            b.set_line_break_override(Some(&inline_box_breaks));
        }
        b.push_default(StyleProperty::FontFamily(FontFamily::Source(Cow::Borrowed(if st.mono { &*mono } else { &*body }))));
        b.push_default(StyleProperty::FontSize(st.size));
        // Optical size follows the point size, as CoreText does for SF (CSS `font-optical-sizing: auto`).
        b.push_default(optical_size(st.size));
        b.push_default(StyleProperty::LineHeight(LineHeight::FontSizeRelative(st.line_height)));
        b.push_default(StyleProperty::Brush(Paint { color: st.color, ..Paint::default() }));
        if st.bold {
            b.push_default(StyleProperty::FontWeight(FontWeight::BOLD));
        }
        for (r, s) in &f.spans {
            if *s == SpanState::default() {
                continue;
            }
            if s.bold {
                b.push(StyleProperty::FontWeight(FontWeight::BOLD), r.clone());
            }
            if s.italic {
                b.push(StyleProperty::FontStyle(FontStyle::Italic), r.clone());
            }
            if s.mono && !st.mono {
                b.push(StyleProperty::FontFamily(FontFamily::Source(Cow::Borrowed(&*mono))), r.clone());
                b.push(StyleProperty::FontSize(st.size * 0.88), r.clone());
                b.push(optical_size(st.size * 0.88), r.clone());
            }
            if s.sup != 0 {
                let size = if s.mono && !st.mono { st.size * 0.88 } else { st.size } * 0.75;
                b.push(StyleProperty::FontSize(size), r.clone());
                b.push(optical_size(size), r.clone());
                b.push(StyleProperty::VerticalAlign(if s.sup > 0 { VerticalAlign::SUPER } else { VerticalAlign::SUB }), r.clone());
            }
            if s.strike {
                b.push(StyleProperty::Strikethrough(true), r.clone());
            }
            if s.underline {
                b.push(StyleProperty::Underline(true), r.clone());
            }
            let paint = span_paint(s, st);
            if paint != (Paint { color: st.color, ..Paint::default() }) {
                b.push(StyleProperty::Brush(paint), r.clone());
            }
        }
        // Adjacent CJK punctuation such as 」（ or ）。 is squeezed: the one that should give up its
        // blank half is drawn half-width ('halt'), as CSS `text-spacing-trim: trim-adjacent` does.
        for r in punctuation_to_trim(text) {
            b.push(StyleProperty::FontFeatures(FontFeatures::List(Cow::Borrowed(&HALF_WIDTH))), r);
        }
        if self.cjk_spacing && !st.mono {
            let gap = st.size * CJK_GAP_EM;
            for (r, edge) in cjk_latin_gaps(text, &f.spans) {
                b.push(StyleProperty::LetterSpacing(gap), r.clone());
                if let Some(s) = edge {
                    b.push(StyleProperty::Brush(Paint { gap, ..span_paint(&s, st) }), r);
                }
            }
        }
        for ib in &f.boxes {
            b.push_inline_box(ib.clone());
        }
        let layout = b.build(text);
        self.para_cache.insert(key, ParaEntry { layout, objs: f.objs.clone(), used: self.generation, broken: None });
        key
    }

    fn flat_widths(&mut self, f: Flat, st: &ParaStyle, lx: &mut Lx) -> ContentWidths {
        let key = self.ensure_layout(&f, st);
        lx.paras.push(key);
        self.para_cache[&key].layout.calculate_content_widths()
    }

    #[allow(clippy::too_many_arguments)]
    fn place(&mut self, f: Flat, st: &ParaStyle, max_w: f32, x: f32, y: f32, lx: &mut Lx, register: bool) -> ParaOut {
        let key = self.ensure_layout(&f, st);
        lx.paras.push(key);
        let mut e = self.para_cache.remove(&key).expect("paragraph just ensured");
        break_entry(&mut e, max_w, st.align);
        let r = emit_layout(&e.layout, &e.objs, x, y, &mut self.fonts, &mut lx.items);
        // Checkboxes in the text are clicked like a task's box; eyes show / hide their content.
        if !f.clicks.is_empty() {
            for line in e.layout.lines() {
                for item in line.items() {
                    let PositionedLayoutItem::InlineBox(ib) = item else { continue };
                    if let Some((_, r, kind)) = f.clicks.iter().find(|c| c.0 as u64 == ib.id) {
                        let s = ib.height;
                        let (bx, bw) = if *kind == TargetKind::Checkbox { (x + ib.x + (ib.width - s) / 2.0, s) } else { (x + ib.x, ib.width) };
                        lx.targets.push(Target { src: lx.rel(r), x: bx - 3.0, y: y + ib.y - 3.0, w: bw + 6.0, h: s + 6.0, kind: kind.clone() });
                    }
                }
            }
        }
        self.para_cache.insert(key, e);
        if register && !f.runs.is_empty() {
            let lo = f.runs.iter().map(|r| r.src).min().unwrap_or(lx.base);
            let hi = f.runs.iter().map(|r| r.src + r.slen).max().unwrap_or(lo);
            let runs = f.runs.iter().map(|m| MapRun { src: m.src - lx.base, ..*m }).collect();
            let text_h = st.size * st.line_height;
            lx.places.push(ParaPlace { key, x, y, w: max_w, h: r.height, align: st.align, runs, src: lo - lx.base..hi - lx.base, text_h });
        }
        r
    }

    // -----------------------------------------------------------------------
    // Geometry for editing (document coordinates, absolute source offsets)
    // -----------------------------------------------------------------------

    /// Runs `f` on a placed paragraph's layout, broken at the width it was placed with.
    pub(crate) fn with_layout<T>(&mut self, place: &ParaPlace, f: impl FnOnce(&Layout<Paint>) -> T) -> Option<T> {
        let e = self.para_cache.get_mut(&place.key)?;
        break_entry(e, place.w, place.align);
        Some(f(&e.layout))
    }

    /// Index of the top-level block containing source offset `p` (inclusive ends).
    pub(crate) fn block_index(&self, p: usize) -> Option<usize> {
        if self.placed.is_empty() {
            return None;
        }
        let i = self.placed.partition_point(|b| b.src.end < p);
        Some(i.min(self.placed.len() - 1))
    }

    /// Caret rectangle (x, y, w, h) for source offset `p`.
    pub fn caret_rect(&mut self, p: usize, affinity: Affinity) -> Option<(f32, f32, f32, f32)> {
        let bi = self.block_index(p)?;
        let (by, base, block) = (self.placed[bi].y, self.placed[bi].src.start, self.placed[bi].block.clone());
        let rel = p.saturating_sub(base);
        let cx = self.content_x;
        // Exact display position first, then the nearest one in a paragraph covering `p`.
        let mut pick: Option<(&ParaPlace, usize)> = None;
        for place in &block.places {
            if let Some(d) = src_to_disp(&place.runs, rel) {
                pick = Some((place, d));
                break;
            }
        }
        if pick.is_none() {
            if let Some(place) = block.places.iter().find(|pl| pl.src.start <= rel && rel <= pl.src.end) {
                pick = Some((place, src_to_disp_clamped(&place.runs, rel)));
            }
        }
        if let Some((place, d)) = pick {
            let (bb, baseline) = self.with_layout(place, |l| {
                let bb = Cursor::from_byte_index(l, d, affinity).geometry(l, 1.5);
                let mid = ((bb.y0 + bb.y1) / 2.0) as f32;
                let baseline = l
                    .lines()
                    .map(|ln| *ln.metrics())
                    .find(|m| m.block_min_coord <= mid && mid <= m.block_max_coord)
                    .map(|m| m.baseline);
                (bb, baseline)
            })?;
            let (mut top, mut h) = (bb.y0 as f32, (bb.y1 - bb.y0) as f32);
            // A line made tall by a picture or formula: a text-sized caret on the baseline.
            if let Some(b) = baseline.filter(|_| h > place.text_h * 1.25) {
                top = b - place.text_h * 0.72;
                h = place.text_h;
            }
            return Some((cx + place.x + bb.x0 as f32, by + place.y + top, 1.5, h));
        }
        let t = block.targets.iter().find(|t| t.kind == TargetKind::Line && t.src.start <= rel && rel <= t.src.end)?;
        // An empty line of a right-to-left document: the caret at its right end, where typing starts.
        let x = if self.default_rtl && t.src.start == t.src.end { t.x + (t.w - 1.5).max(0.0) } else { t.x };
        Some((cx + x, by + t.y, 1.5, t.h))
    }

    /// What is wrong with the caret's geometry, if anything: no rectangle, a rectangle too short
    /// to see, or one overlapping a paragraph the caret is not in (a caret floating between lines).
    pub(crate) fn caret_problem(&mut self) -> Option<String> {
        let p = self.caret_pos();
        let Some(r) = self.caret_rect(p, self.ed.affinity) else {
            return Some(format!("no caret rectangle at {p}"));
        };
        if r.3 < 6.0 {
            return Some(format!("caret at {p} is only {:.1}pt tall", r.3));
        }
        let bi = self.block_index(p)?;
        let cx = self.content_x;
        let (lo, hi) = (bi.saturating_sub(2), (bi + 3).min(self.placed.len()));
        for b in lo..hi {
            let (by, base, block) = (self.placed[b].y, self.placed[b].src.start, self.placed[b].block.clone());
            for pl in &block.places {
                let owns = p >= base && p - base >= pl.src.start && p - base <= pl.src.end && src_to_disp(&pl.runs, p - base).is_some();
                if owns {
                    continue;
                }
                let (x0, y0, x1, y1) = (cx + pl.x, by + pl.y, cx + pl.x + pl.w, by + pl.y + pl.h);
                let (top, bottom) = (r.1 + 1.0, r.1 + r.3 - 1.0);
                if r.0 >= x0 && r.0 <= x1 && top < y1 && bottom > y0 {
                    return Some(format!(
                        "caret at {p} ({:.0},{:.0} h{:.0}) overlaps the paragraph of source {}..{} ({x0:.0},{y0:.0}–{y1:.0})",
                        r.0,
                        r.1,
                        r.3,
                        base + pl.src.start,
                        base + pl.src.end
                    ));
                }
            }
        }
        None
    }

    /// Rectangles covering source range `lo..hi`, limited to blocks intersecting `y0..y1`.
    pub fn range_rects(&mut self, lo: usize, hi: usize, y0: f32, y1: f32) -> Vec<(f32, f32, f32, f32)> {
        let mut out = Vec::new();
        let cx = self.content_x;
        let first = self.placed.partition_point(|b| b.src.end < lo);
        let blocks: Vec<(f32, usize, Arc<LaidBlock>)> = self.placed[first..]
            .iter()
            .take_while(|b| b.src.start <= hi)
            .filter(|b| b.y <= y1 && b.y + b.block.height >= y0)
            .map(|b| (b.y, b.src.start, b.block.clone()))
            .collect();
        for (by, base, block) in blocks {
            let n0 = out.len();
            for place in &block.places {
                let s = lo.max(base + place.src.start);
                let e = hi.min(base + place.src.end);
                if s >= e {
                    continue;
                }
                let d0 = src_to_disp_clamped(&place.runs, s - base);
                let d1 = src_to_disp_clamped(&place.runs, e - base);
                let rects = self
                    .with_layout(place, |l| {
                        let a = Cursor::from_byte_index(l, d0, Affinity::Downstream);
                        let b = Cursor::from_byte_index(l, d1, Affinity::Upstream);
                        Selection::new(a, b).geometry(l)
                    })
                    .unwrap_or_default();
                for (bb, _) in rects {
                    out.push((cx + place.x + bb.x0 as f32, by + place.y + bb.y0 as f32, (bb.x1 - bb.x0) as f32, (bb.y1 - bb.y0) as f32));
                }
            }
            for t in &block.targets {
                let (s, e) = (base + t.src.start, base + t.src.end);
                if t.kind == TargetKind::Line && lo <= s && e <= hi && lo < hi {
                    let w = if t.src.start == t.src.end { 6.0 } else { t.w };
                    out.push((cx + t.x, by + t.y, w, t.h));
                }
            }
            // Parts of a wide table scrolled out of the column are not shown.
            if !block.scrolls.is_empty() {
                let mut i = n0;
                while i < out.len() {
                    let (x, y, w, h) = out[i];
                    let mid = y + h / 2.0 - by;
                    if let Some(s) = block.scrolls.iter().find(|s| mid >= s.y && mid < s.y + s.h) {
                        let (a, b) = (x.max(cx + s.x), (x + w).min(cx + s.x + s.w));
                        if b <= a {
                            out.remove(i);
                            continue;
                        }
                        out[i] = (a, y, b - a, h);
                    }
                    i += 1;
                }
            }
        }
        out
    }

    /// Source offset under the document point (x, y), the affinity there, and the checkbox under
    /// the point if any.
    pub(crate) fn hit(&mut self, x: f32, y: f32) -> (usize, Affinity, Option<R>) {
        let (p, affinity, checkbox, _) = self.hit_at(x, y);
        (p, affinity, checkbox)
    }

    /// `hit`, and whether the point is on text (false: on a block drawn whole, such as a formula,
    /// an image or a custom block, whose target is its source start).
    pub(crate) fn hit_at(&mut self, x: f32, y: f32) -> (usize, Affinity, Option<R>, bool) {
        if self.placed.is_empty() {
            return (0, Affinity::Downstream, None, false);
        }
        let i = self.placed.partition_point(|b| b.y + b.block.height < y).min(self.placed.len() - 1);
        // In a gap between blocks, take the nearer one.
        let mut bi = i;
        if i > 0 && y < self.placed[i].y {
            let above = &self.placed[i - 1];
            if y - (above.y + above.block.height) < self.placed[i].y - y {
                bi = i - 1;
            }
        }
        let (by, base, block) = (self.placed[bi].y, self.placed[bi].src.start, self.placed[bi].block.clone());
        let (mut px, py) = (x - self.content_x, y - by);
        // Beside a wide table: its visible part, not the cells scrolled out of the column.
        if let Some(s) = block.scrolls.iter().find(|s| py >= s.y && py < s.y + s.h) {
            px = px.clamp(s.x, s.x + s.w - 0.5);
        }
        for t in &block.targets {
            if t.kind == TargetKind::Checkbox && px >= t.x && px <= t.x + t.w && py >= t.y && py <= t.y + t.h {
                return (base + t.src.start, Affinity::Downstream, Some(base + t.src.start..base + t.src.end), false);
            }
        }
        let dist = |x0: f32, y0: f32, w: f32, h: f32| {
            let dx = (x0 - px).max(px - (x0 + w)).max(0.0);
            let dy = (y0 - py).max(py - (y0 + h)).max(0.0);
            dy * 1000.0 + dx
        };
        // In a table cell (also below a short cell's text, beside a taller one): only that cell's text.
        let cell = block.targets.iter().find(|t| t.kind == TargetKind::Cell && px >= t.x && px < t.x + t.w && py >= t.y && py < t.y + t.h);
        let in_cell = |p: &&ParaPlace| cell.is_none_or(|c| p.x >= c.x && p.x < c.x + c.w && p.y >= c.y && p.y < c.y + c.h);
        let best_place = block.places.iter().filter(in_cell).map(|p| (dist(p.x, p.y, p.w, p.h), p)).min_by(|a, b| a.0.total_cmp(&b.0));
        if let (Some(c), None) = (cell, &best_place) {
            return (base + c.src.end, Affinity::Downstream, None, true);
        }
        let best_target = block
            .targets
            .iter()
            .filter(|t| t.kind == TargetKind::Line && cell.is_none())
            .map(|t| (dist(t.x, t.y, t.w, t.h), t))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let use_place = match (&best_place, &best_target) {
            (Some((dp, _)), Some((dt, _))) => dp <= dt,
            (Some(_), None) => true,
            _ => false,
        };
        if use_place {
            let (_, place) = best_place.expect("checked above");
            let (lx, ly) = (px - place.x, py - place.y);
            return match self.with_layout(place, |l| Cursor::from_point(l, lx, ly)) {
                Some(c) => (base + disp_to_src(&place.runs, c.index()), c.affinity(), None, true),
                None => (base + place.src.start, Affinity::Downstream, None, true),
            };
        }
        match best_target {
            Some((_, t)) => (base + t.src.start, Affinity::Downstream, None, false),
            None => (base, Affinity::Downstream, None, false),
        }
    }

    /// The source offset on the visual line above (`dir < 0`) or below the caret, nearest to `x`.
    /// Returns the source offset and the found line's top / bottom (document coordinates).
    pub(crate) fn line_target(&mut self, caret: (f32, f32, f32, f32), x: f32, dir: i32) -> Option<(usize, f32, f32)> {
        let bi = self.block_index(self.ed.focus)?;
        let lo = bi.saturating_sub(3);
        let hi = (bi + 4).min(self.placed.len());
        let cx = self.content_x;
        let (top, bottom) = (caret.1, caret.1 + caret.3);
        // (sort key, horizontal distance, block, place, target, line top, line bottom)
        type Best = Option<(f32, f32, usize, Option<usize>, Option<usize>, f32, f32)>;
        let mut best: Best = None;
        let consider = |t: f32, btm: f32, l: f32, r: f32, b: usize, place: Option<usize>, target: Option<usize>, best: &mut Best| {
            let ok = if dir < 0 { btm <= top + 0.5 } else { t >= bottom - 0.5 };
            if !ok {
                return;
            }
            let key = if dir < 0 { -btm } else { t };
            let dx = (l - x).max(x - r).max(0.0);
            let better = match best {
                None => true,
                Some((k, d, ..)) => key < *k - 0.5 || ((key - *k).abs() <= 0.5 && dx < *d),
            };
            if better {
                *best = Some((key, dx, b, place, target, t, btm));
            }
        };
        for b in lo..hi {
            let (by, block) = (self.placed[b].y, self.placed[b].block.clone());
            for (pi, place) in block.places.iter().enumerate() {
                let lines: Vec<(f32, f32)> = self
                    .with_layout(place, |l| l.lines().map(|ln| (ln.metrics().block_min_coord, ln.metrics().block_max_coord)).collect())
                    .unwrap_or_default();
                for (t, btm) in lines {
                    consider(by + place.y + t, by + place.y + btm, cx + place.x, cx + place.x + place.w, b, Some(pi), None, &mut best);
                }
            }
            for (ti, t) in block.targets.iter().enumerate() {
                if t.kind == TargetKind::Line {
                    consider(by + t.y, by + t.y + t.h, cx + t.x, cx + t.x + t.w, b, None, Some(ti), &mut best);
                }
            }
        }
        let (_, _, b, place, target, top, bottom) = best?;
        let mid = (top + bottom) / 2.0;
        let (by, base, block) = (self.placed[b].y, self.placed[b].src.start, self.placed[b].block.clone());
        if let Some(pi) = place {
            let pl = &block.places[pi];
            let (lx, ly) = (x - cx - pl.x, mid - by - pl.y);
            let c = self.with_layout(pl, |l| Cursor::from_point(l, lx, ly))?;
            return Some((base + disp_to_src(&pl.runs, c.index()), top, bottom));
        }
        target.map(|ti| (base + block.targets[ti].src.start, top, bottom))
    }

    /// ← / → at `p` in a paragraph holding right-to-left text: whether the key (`right`: →) moves
    /// to later offsets, following the text on screen (as macOS and Obsidian do: in Arabic → goes
    /// back). None in a paragraph without any (← back, → forward, as always).
    pub(crate) fn arrow_forward(&mut self, p: usize, affinity: Affinity, right: bool) -> Option<bool> {
        let bi = self.block_index(p)?;
        let (base, block) = (self.placed[bi].src.start, self.placed[bi].block.clone());
        let rel = p.checked_sub(base)?;
        let place = block.places.iter().find(|pl| src_to_disp(&pl.runs, rel).is_some())?;
        let d = src_to_disp(&place.runs, rel)?;
        self.with_layout(place, |l| {
            let any_rtl = l.is_rtl()
                || l.lines().any(|ln| ln.items().any(|it| matches!(it, PositionedLayoutItem::GlyphRun(g) if g.run().is_rtl())));
            if !any_rtl {
                return None;
            }
            let c = Cursor::from_byte_index(l, d, affinity);
            let n = if right { c.next_visual(l) } else { c.previous_visual(l) };
            Some(if n.index() != d { n.index() > d } else { right != l.is_rtl() })
        })
        .flatten()
    }

    /// Whether the paragraph holding `p` reads right to left.
    pub(crate) fn para_rtl(&mut self, p: usize) -> Option<bool> {
        let bi = self.block_index(p)?;
        let (base, block) = (self.placed[bi].src.start, self.placed[bi].block.clone());
        let rel = p.checked_sub(base)?;
        let place = block.places.iter().find(|pl| src_to_disp(&pl.runs, rel).is_some())?;
        self.with_layout(place, |l| l.is_rtl())
    }

    /// Source range of the visual line holding `p` (for Home / End).
    pub(crate) fn visual_line(&mut self, p: usize, affinity: Affinity) -> Option<(usize, usize)> {
        let bi = self.block_index(p)?;
        let (base, block) = (self.placed[bi].src.start, self.placed[bi].block.clone());
        let rel = p.saturating_sub(base);
        let place = block.places.iter().find(|pl| src_to_disp(&pl.runs, rel).is_some())?;
        let d = src_to_disp(&place.runs, rel)?;
        let (s, e) = self.with_layout(place, |l| {
            let sel = Selection::from_byte_index(l, d, affinity);
            (sel.line_start(l, false).focus().index(), sel.line_end(l, false).focus().index())
        })?;
        Some((base + disp_to_src(&place.runs, s), base + disp_to_src(&place.runs, e)))
    }
}

/// Link definitions one after another read as one group: no paragraph gap between them.
fn both_link_defs(a: &Block, b: &Block) -> bool {
    matches!(a.kind, BlockKind::LinkDef { .. }) && matches!(b.kind, BlockKind::LinkDef { .. })
}

/// Whether inline node `k` has a line break (or nothing) on both sides.
fn alone_on_line(nodes: &[Inline], k: usize) -> bool {
    let breaks = |n: Option<&Inline>| {
        n.is_none_or(|n| matches!(n.kind, InlineKind::SoftBreak | InlineKind::HardBreak | InlineKind::Html { tag: HtmlTag::Br, .. }))
    };
    breaks(k.checked_sub(1).map(|j| &nodes[j])) && breaks(nodes.get(k + 1))
}

/// Source lines joined with `\n`.
fn joined_lines(src: &str, lines: &[R]) -> String {
    lines.iter().map(|l| &src[l.clone()]).collect::<Vec<_>>().join("\n")
}

fn break_entry(e: &mut ParaEntry, w: f32, align: Align) {
    if e.broken == Some((w.to_bits(), align)) {
        return;
    }
    // `:--` / `--:` / `align="right"` are sides of the page whatever the text's direction.
    let a = match align {
        Align::Center => Alignment::Center,
        Align::Right => Alignment::Right,
        Align::Left => Alignment::Left,
        Align::None => Alignment::Start,
    };
    e.layout.set_alignment(a, AlignmentOptions::default());
    e.layout.break_all_lines(Some(w.max(1.0)));
    e.broken = Some((w.to_bits(), align));
}

/// Display offset for source offset `s`, if `s` is shown.
pub(crate) fn src_to_disp(runs: &[MapRun], s: usize) -> Option<usize> {
    for r in runs {
        if r.atomic {
            if s == r.src {
                return Some(r.disp);
            }
            if s == r.src + r.slen {
                return Some(r.disp + r.dlen);
            }
        } else if r.src <= s && s <= r.src + r.slen {
            return Some(r.disp + (s - r.src));
        }
    }
    None
}

/// Nearest display offset for a source offset that may be hidden.
pub(crate) fn src_to_disp_clamped(runs: &[MapRun], s: usize) -> usize {
    if let Some(d) = src_to_disp(runs, s) {
        return d;
    }
    let mut best = (usize::MAX, 0);
    for r in runs {
        for (sp, dp) in [(r.src, r.disp), (r.src + r.slen, r.disp + r.dlen)] {
            let dist = sp.abs_diff(s);
            if dist < best.0 {
                best = (dist, dp);
            }
        }
    }
    best.1
}

/// Source offset for display offset `d`. At the boundary between two runs the earlier run's end
/// wins (so a click just before hidden markers lands before them).
pub(crate) fn disp_to_src(runs: &[MapRun], d: usize) -> usize {
    let mut at_end: Option<usize> = None;
    for r in runs {
        if d < r.disp {
            break;
        }
        let end = r.disp + r.dlen;
        if d == end && (r.dlen > 0 || d == r.disp) && !(r.dlen == 0 && at_end.is_some()) {
            at_end = Some(r.src + r.slen);
            continue;
        }
        if d < end {
            if d == r.disp {
                if let Some(a) = at_end {
                    return a;
                }
            }
            if r.atomic {
                return if (d - r.disp) * 2 >= r.dlen { r.src + r.slen } else { r.src };
            }
            return r.src + (d - r.disp);
        }
    }
    at_end.unwrap_or_else(|| runs.last().map_or(0, |r| r.src + r.slen))
}

fn emit_layout(layout: &Layout<Paint>, objs: &[BoxObj], ox: f32, oy: f32, fonts: &mut FontRegistry, out: &mut Vec<Item>) -> ParaOut {
    let mut bg: Vec<Item> = Vec::new();
    let mut fg = Vec::new();
    for line in layout.lines() {
        // Backgrounds of neighbouring runs on this line merge (a tag or code span set in two fonts,
        // `#` and Chinese, is one pill, not two overlapping ones).
        let line_bg = bg.len();
        // ... and stay inside the line box: with a line height smaller than the font's (headings,
        // table cells) a highlight running over two lines would overlap itself and look darker there.
        let lm = line.metrics();
        let (line_top, line_bottom) = (oy + lm.block_min_coord, oy + lm.block_max_coord);
        for item in line.items() {
            match item {
                PositionedLayoutItem::GlyphRun(gr) => {
                    let run = gr.run();
                    let font = run.font();
                    let synth = run.synthesis();
                    let set: Vec<(u32, f32)> =
                        synth.variation_settings().iter().map(|(t, v)| (u32::from_be_bytes(t.to_be_bytes()), *v)).collect();
                    let vars = fonts.instance(&font.data, font.index, &set, run.font_size());
                    let fid = fonts.intern(&font.data, font.index, &vars);
                    let style = gr.style();
                    let paint = style.brush;
                    let m = run.font_metrics();
                    let x0 = ox + gr.offset();
                    let base = oy + gr.baseline();
                    let adv = gr.advance();
                    // Decorations end at the text: a CJK–Latin gap after it is blank.
                    let deco_w = adv - paint.gap;
                    if paint.bg != 0 {
                        let (l, r) = (x0 - 2.0, x0 + deco_w + 2.0);
                        let (t, b) = ((base - m.ascent - 1.0).max(line_top), (base + m.descent + 1.0).min(line_bottom));
                        let this_line = bg.len() > line_bg;
                        match bg.last_mut() {
                            // Only runs that touch (the rectangle reaches 2 pt past its text): a blank
                            // between two tags keeps them apart.
                            Some(Item::Rect { x, y, w, h, color, .. }) if this_line && *color == paint.bg && (x0 - (*x + *w - 2.0)).abs() < 0.5 => {
                                let (nl, nt, nr, nb) = (x.min(l), y.min(t), (*x + *w).max(r), (*y + *h).max(b));
                                (*x, *y, *w, *h) = (nl, nt, nr - nl, nb - nt);
                            }
                            _ => bg.push(Item::Rect { x: l, y: t, w: r - l, h: b - t, color: paint.bg, radius: 4.0 }),
                        }
                    }
                    let glyphs: Vec<GlyphPos> = gr.positioned_glyphs().map(|g| GlyphPos { id: g.id as u16, x: ox + g.x, y: oy + g.y }).collect();
                    fg.push(Item::Glyphs { font: fid, size: run.font_size(), color: paint.color, embolden: synth.embolden(), skew: synth.skew().unwrap_or(0.0), glyphs });
                    if let Some(d) = &style.underline {
                        let off = d.offset.unwrap_or(m.underline_offset);
                        let sz = d.size.unwrap_or(m.underline_size).max(1.0);
                        let c = if d.brush.color != 0 { d.brush.color } else { paint.color };
                        fg.push(Item::Rect { x: x0, y: base - off, w: deco_w, h: sz, color: c, radius: 0.0 });
                    }
                    if let Some(d) = &style.strikethrough {
                        let off = d.offset.unwrap_or(m.strikethrough_offset);
                        let sz = d.size.unwrap_or(m.strikethrough_size).max(1.0);
                        let c = if d.brush.color != 0 { d.brush.color } else { paint.color };
                        fg.push(Item::Rect { x: x0, y: base - off, w: deco_w, h: sz, color: c, radius: 0.0 });
                    }
                }
                PositionedLayoutItem::InlineBox(ib) => match objs.get(ib.id as usize) {
                    Some(BoxObj::Math(mb)) => {
                        for it in &mb.items {
                            fg.push(it.translated(ox + ib.x, oy + ib.y));
                        }
                    }
                    Some(BoxObj::Image(id)) => {
                        fg.push(Item::Image { id: *id, x: ox + ib.x, y: oy + ib.y, w: ib.width, h: ib.height });
                    }
                    Some(BoxObj::LinkIcon(color)) => {
                        let s = ib.height;
                        fg.extend(link_icon(ox + ib.x + (ib.width - s) / 2.0, oy + ib.y, s, *color));
                    }
                    Some(BoxObj::HostIcon { id, color }) => {
                        fg.push(Item::Icon { id: *id, x: ox + ib.x, y: oy + ib.y, w: ib.height, h: ib.height, color: *color });
                    }
                    Some(BoxObj::Eye { slash, color, bg }) => {
                        if *bg != 0 {
                            fg.push(Item::Rect { x: ox + ib.x, y: oy + ib.y, w: ib.width, h: ib.height, color: *bg, radius: ib.height / 2.0 });
                        }
                        let s = ib.height * if *bg != 0 { 0.8 } else { 1.0 };
                        fg.extend(eye_icon(ox + ib.x + (ib.width - s) / 2.0, oy + ib.y + (ib.height - s) / 2.0, s, *slash, *color));
                    }
                    Some(BoxObj::Chevron { open, rtl, color }) => {
                        let s = ib.height;
                        let (cx, cy, a) = (ox + ib.x + ib.width / 2.0, oy + ib.y + ib.height / 2.0, s * 0.26);
                        let ops = if *open {
                            vec![PathOp::Move(cx - a, cy - a * 0.45), PathOp::Line(cx + a, cy - a * 0.45), PathOp::Line(cx, cy + a * 0.75), PathOp::Close]
                        } else if *rtl {
                            vec![PathOp::Move(cx + a * 0.45, cy - a), PathOp::Line(cx - a * 0.75, cy), PathOp::Line(cx + a * 0.45, cy + a), PathOp::Close]
                        } else {
                            vec![PathOp::Move(cx - a * 0.45, cy - a), PathOp::Line(cx + a * 0.75, cy), PathOp::Line(cx - a * 0.45, cy + a), PathOp::Close]
                        };
                        fg.push(Item::Path { ops, color: *color, fill: true, width: 0.0 });
                    }
                    Some(BoxObj::Checkbox { checked, accent, muted }) => {
                        let s = ib.height;
                        fg.extend(checkbox_items(ox + ib.x + (ib.width - s) / 2.0, oy + ib.y, s, *checked, *accent, *muted));
                    }
                    None => {}
                },
            }
        }
    }
    out.extend(bg);
    out.extend(fg);
    ParaOut { height: layout.height(), first_baseline: layout.first_baseline().unwrap_or(0.0) }
}

/// `[text](address "title")`: the `(…)` part, which editing may draw as one link icon. None for
/// other links (`[text][label]`, `[label]`).
pub(crate) fn collapsible_url(src: &str, r: &R, text: &R) -> Option<R> {
    let b = src.as_bytes();
    (b.get(text.end) == Some(&b']') && b.get(text.end + 1) == Some(&b'(') && r.end >= text.end + 3 && b[r.end - 1] == b')').then(|| text.end + 1..r.end)
}

/// An eye in the square of side `s` at (x, y), stroked in `color`; struck through when `slash`.
fn eye_icon(x: f32, y: f32, s: f32, slash: bool, color: u32) -> Vec<Item> {
    let width = (s * 0.085).max(1.2);
    let r = s * 0.14;
    let mut out = vec![
        Item::Path {
            ops: vec![
                PathOp::Move(x + s * 0.06, y + s * 0.5),
                PathOp::Quad(x + s * 0.5, y + s * 0.06, x + s * 0.94, y + s * 0.5),
                PathOp::Quad(x + s * 0.5, y + s * 0.94, x + s * 0.06, y + s * 0.5),
                PathOp::Close,
            ],
            color,
            fill: false,
            width,
        },
        Item::Rect { x: x + s * 0.5 - r, y: y + s * 0.5 - r, w: 2.0 * r, h: 2.0 * r, color, radius: r },
    ];
    if slash {
        out.push(Item::Line { x0: x + s * 0.16, y0: y + s * 0.16, x1: x + s * 0.84, y1: y + s * 0.84, color, width });
    }
    out
}

/// A task's checkbox in the square of side `s` at (x, y): filled in `accent` with a tick when
/// `done`, else an outline in `muted`.
fn checkbox_items(x: f32, y: f32, s: f32, done: bool, accent: u32, muted: u32) -> Vec<Item> {
    if !done {
        return vec![Item::StrokeRect { x, y, w: s, h: s, color: muted, radius: 3.0, width: 1.2 }];
    }
    vec![
        Item::Rect { x, y, w: s, h: s, color: accent, radius: 3.0 },
        Item::Path {
            ops: vec![PathOp::Move(x + s * 0.24, y + s * 0.52), PathOp::Line(x + s * 0.43, y + s * 0.71), PathOp::Line(x + s * 0.77, y + s * 0.31)],
            color: 0xFFFF_FFFF,
            fill: false,
            width: (s * 0.13).max(1.5),
        },
    ]
}

/// Distance from the top of an icon of side `side` to the baseline: the icon is centred on the
/// middle of lowercase letters of font size `size`.
fn icon_baseline(side: f32, size: f32) -> f32 {
    side / 2.0 + size * 0.3
}

/// A link icon (two chain links) in the square of side `s` at (x, y), stroked in `color`.
fn link_icon(x: f32, y: f32, s: f32, color: u32) -> Vec<Item> {
    let d = (std::f32::consts::FRAC_1_SQRT_2, -std::f32::consts::FRAC_1_SQRT_2);
    let n = (-d.1, d.0);
    let (half, rho) = (0.2 * s, 0.155 * s);
    let k = 0.5523 * rho;
    let pt = |c: (f32, f32), a: f32, b: f32| (c.0 + d.0 * a + n.0 * b, c.1 + d.1 * a + n.1 * b);
    let capsule = |cx: f32, cy: f32| {
        let c = (x + cx * s, y + cy * s);
        let (a, b) = (pt(c, -half, 0.0), pt(c, half, 0.0));
        let at = |p: (f32, f32), u: f32, v: f32| pt(p, u, v);
        let mut ops = vec![PathOp::Move(at(a, 0.0, rho).0, at(a, 0.0, rho).1)];
        let l = at(b, 0.0, rho);
        ops.push(PathOp::Line(l.0, l.1));
        // Round the far end (b), then back along the other side and round the near end (a).
        for (end, sign) in [(b, 1.0f32), (a, -1.0)] {
            let p0 = at(end, 0.0, rho * sign);
            let p1 = at(end, rho * sign, 0.0);
            let p2 = at(end, 0.0, -rho * sign);
            let c1 = (p0.0 + d.0 * k * sign, p0.1 + d.1 * k * sign);
            let c2 = (p1.0 + n.0 * k * sign, p1.1 + n.1 * k * sign);
            ops.push(PathOp::Cubic(c1.0, c1.1, c2.0, c2.1, p1.0, p1.1));
            let c3 = (p1.0 - n.0 * k * sign, p1.1 - n.1 * k * sign);
            let c4 = (p2.0 + d.0 * k * sign, p2.1 + d.1 * k * sign);
            ops.push(PathOp::Cubic(c3.0, c3.1, c4.0, c4.1, p2.0, p2.1));
            if sign > 0.0 {
                let l = at(a, 0.0, -rho);
                ops.push(PathOp::Line(l.0, l.1));
            }
        }
        ops.push(PathOp::Close);
        Item::Path { ops, color, fill: false, width: (0.095 * s).max(1.0) }
    };
    vec![capsule(0.36, 0.64), capsule(0.64, 0.36)]
}

/// Parley allows a line break around an inline box (formula, picture) by default (UAX #14 LB20),
/// even right before a full-width comma. This keeps kinsoku there: no break before punctuation
/// that must not start a line, nor after one that must not end it.
fn inline_box_breaks(ctx: parley::LineBreakContext) -> Option<bool> {
    const OBJECT: char = '\u{FFFC}';
    if (ctx.before == OBJECT && no_line_start(ctx.after)) || (ctx.after == OBJECT && no_line_end(ctx.before)) {
        Some(false)
    } else {
        None
    }
}

/// Opening punctuation that must not end a line.
fn no_line_end(c: char) -> bool {
    matches!(c, '（' | '「' | '『' | '【' | '〔' | '〈' | '《' | '〖' | '〘' | '〚' | '［' | '｛' | '‘' | '“' | '(' | '[' | '{')
}

/// Characters that must not start a line (kinsoku): Chinese / Japanese closing punctuation and the
/// ASCII ones.
fn no_line_start(c: char) -> bool {
    matches!(
        c,
        '，' | '。' | '、' | '；' | '：' | '？' | '！' | '）' | '」' | '』' | '】' | '〕' | '〉' | '》' | '〗' | '〙' | '〛' | '］' | '｝'
            | '’' | '”' | '…' | '‥' | '・' | 'ー' | '～' | '％' | ',' | '.' | ';' | ':' | '?' | '!' | ')' | ']' | '}' | '%'
    )
}

/// A copy of `lb` with its wide tables scrolled by `offs` (one per `HScroll`): what is drawn
/// between each `Item::Clip` and its `Unclip`, and the paragraphs and caret targets in the table,
/// move left; everything else stays.
fn shift_tables(lb: &LaidBlock, offs: &[f32]) -> LaidBlock {
    let (mut k, mut cur) = (0, 0.0);
    let items = lb
        .items
        .iter()
        .map(|it| match it {
            Item::Clip { .. } => {
                cur = offs.get(k).copied().unwrap_or(0.0);
                k += 1;
                it.clone()
            }
            Item::Unclip => {
                cur = 0.0;
                it.clone()
            }
            _ if cur != 0.0 => it.translated(-cur, 0.0),
            _ => it.clone(),
        })
        .collect();
    let off_at = |x: f32, y: f32| {
        lb.scrolls.iter().zip(offs).find(|(s, _)| y >= s.y && y < s.y + s.h && x >= s.x - 0.5).map_or(0.0, |(_, o)| *o)
    };
    LaidBlock {
        height: lb.height,
        items,
        paras: lb.paras.clone(),
        places: lb.places.iter().map(|p| ParaPlace { x: p.x - off_at(p.x, p.y), ..p.clone() }).collect(),
        // A formula's line target spans the column: it stays where the column is.
        targets: lb
            .targets
            .iter()
            .map(|t| if t.kind == TargetKind::Line { t.clone() } else { Target { x: t.x - off_at(t.x, t.y), ..t.clone() } })
            .collect(),
        images: lb.images.clone(),
        image_sig: lb.image_sig,
        customs: lb.customs.clone(),
        custom_sig: lb.custom_sig,
        frames: lb.frames.clone(),
        wikis: lb.wikis.clone(),
        wiki_sig: lb.wiki_sig,
        link_infos: lb.link_infos.clone(),
        link_info_sig: lb.link_info_sig,
        embeds: lb.embeds.clone(),
        embed_sig: lb.embed_sig,
        embed_boxes: lb.embed_boxes.clone(),
        scrolls: lb.scrolls.iter().zip(offs).map(|(s, o)| HScroll { offset: *o, ..s.clone() }).collect(),
        links: lb.links.clone(),
        foreign: lb.foreign.clone(),
    }
}

/// Blank lines. Between two blocks (`edge` false) the first one is only the ordinary paragraph
/// gap and not a caret stop; every further one is a full line the caret can sit on. At the
/// start / end of a container every blank line is such a line.
fn blank_block(lines: &[R], base: usize, edge: bool, gap: f32, line_h: f32, w: f32) -> LaidBlock {
    let k = lines.len();
    let height = if edge { k as f32 * line_h } else { gap + (k.saturating_sub(1)) as f32 * line_h };
    // Between two blocks the last line is the gap; the lines before it are full lines.
    let targets = lines
        .iter()
        .enumerate()
        .filter(|(j, _)| edge || *j + 1 < k)
        .map(|(j, l)| Target { src: l.start - base..l.end - base, x: 0.0, y: j as f32 * line_h, w, h: line_h, kind: TargetKind::Line })
        .collect();
    LaidBlock {
        height,
        items: Vec::new(),
        paras: Vec::new(),
        places: Vec::new(),
        targets,
        images: Vec::new(),
        image_sig: 0,
        customs: Vec::new(),
        custom_sig: 0,
        frames: Vec::new(),
        wikis: Vec::new(),
        wiki_sig: 0,
        link_infos: Vec::new(),
        link_info_sig: 0,
        embeds: Vec::new(),
        embed_sig: 0,
        embed_boxes: Vec::new(),
        scrolls: Vec::new(),
        links: Vec::new(),
        foreign: Vec::new(),
    }
}

/// Hash of what is revealed in `b` for the caret; 0 when nothing is (so the cache is shared
/// with the caret-less layout).
fn reveal_sig(src: &str, b: &Block, rv: Reveal, collapsed: bool, embeds_on: bool) -> u64 {
    let Some(c) = rv.caret else { return 0 };
    if c < b.range.start || c > b.range.end {
        return 0;
    }
    // Editing a property value in the panel looks like the caret-less panel.
    if let BlockKind::FrontMatter { body, .. } = &b.kind {
        if !collapsed && crate::properties::rows(src, body).iter().any(|r| r.value_src.as_ref().is_some_and(|v| v.start <= c && c <= v.end)) {
            return 0;
        }
    }
    let base = b.range.start;
    let mut h = FastHasher::default();
    let mut any = false;
    fn inl(nodes: &[Inline], rv: Reveal, base: usize, h: &mut FastHasher, any: &mut bool) {
        for n in nodes {
            if !rv.at(&n.range) {
                continue;
            }
            let shows = match &n.kind {
                InlineKind::Math { .. } | InlineKind::Image { .. } | InlineKind::Html { tag: HtmlTag::Img, .. } => true,
                InlineKind::Text | InlineKind::SoftBreak => false,
                _ => rv.markers,
            };
            if shows {
                (n.range.start - base, n.range.end - base).hash(h);
                *any = true;
            }
            match &n.kind {
                InlineKind::Delim { children, .. } | InlineKind::Link { children, .. } | InlineKind::Spoiler { children, .. } | InlineKind::Html { children, .. } => {
                    inl(children, rv, base, h, any)
                }
                _ => {}
            }
        }
    }
    fn blk(src: &str, b: &Block, rv: Reveal, embeds_on: bool, base: usize, h: &mut FastHasher, any: &mut bool) {
        if !rv.at(&b.range) {
            return;
        }
        match &b.kind {
            BlockKind::Paragraph(i) => {
                // An embed shows its source instead of the box, markers shown or not.
                if embeds_on && crate::embed::embed_target(src, i).is_some() {
                    (5u8, b.range.start - base).hash(h);
                    *any = true;
                }
                inl(&i.nodes, rv, base, h, any)
            }
            BlockKind::Heading { content, .. } => {
                if rv.markers {
                    (1u8, b.range.start - base).hash(h);
                    *any = true;
                }
                inl(&content.nodes, rv, base, h, any);
            }
            BlockKind::Code { .. } | BlockKind::Math { .. } | BlockKind::Rule { .. } | BlockKind::FrontMatter { .. } | BlockKind::Html { .. } => {
                (2u8, b.range.start - base).hash(h);
                *any = true;
            }
            BlockKind::Footnote { children, .. } => {
                if rv.markers {
                    (4u8, b.range.start - base).hash(h);
                    *any = true;
                }
                children.iter().for_each(|c| blk(src, c, rv, embeds_on, base, h, any));
            }
            BlockKind::LinkDef { .. } | BlockKind::Comment { .. } => {}
            BlockKind::Quote { children } => children.iter().for_each(|c| blk(src, c, rv, embeds_on, base, h, any)),
            BlockKind::Callout { title, line, children, .. } => {
                if rv.marks(line) {
                    (3u8, line.start - base).hash(h);
                    *any = true;
                }
                inl(&title.nodes, rv, base, h, any);
                children.iter().for_each(|c| blk(src, c, rv, embeds_on, base, h, any));
            }
            BlockKind::List { items, .. } => {
                for it in items {
                    it.children.iter().for_each(|c| blk(src, c, rv, embeds_on, base, h, any));
                }
            }
            BlockKind::Table { rows, .. } => {
                for r in rows {
                    for cell in &r.cells {
                        // A `<` / `^` holding the caret is shown as written, not merged.
                        if cell.merge != Merge::No && rv.at(&cell.content) {
                            (6u8, cell.content.start - base).hash(h);
                            *any = true;
                        }
                        inl(&cell.inlines.nodes, rv, base, h, any);
                    }
                }
            }
            BlockKind::Blank { .. } => {}
        }
    }
    blk(src, b, rv, embeds_on, base, &mut h, &mut any);
    if any { h.finish() | 1 } else { 0 }
}

static HALF_WIDTH: [FontFeature; 1] = [FontFeature::new(Tag::new(b"halt"), 1)];

#[derive(Clone, Copy, PartialEq)]
enum Punct {
    Open,
    Close,
    Middle,
}

/// Simplified-Chinese classes: 、。，：；！？ sit on the left of their em box, like closing brackets.
fn punct_class(c: char) -> Option<Punct> {
    match c {
        '「' | '『' | '（' | '〔' | '【' | '《' | '〈' | '［' | '｛' | '“' | '‘' => Some(Punct::Open),
        '」' | '』' | '）' | '〕' | '】' | '》' | '〉' | '］' | '｝' | '”' | '’' | '、' | '。' | '，' | '．' | '：' | '；'
        | '！' | '？' => Some(Punct::Close),
        '・' | '·' => Some(Punct::Middle),
        _ => None,
    }
}

/// Byte ranges of the punctuation marks to draw half-width: an opening mark right after an
/// opening, closing or middle mark, and a closing mark right before a closing or middle mark.
fn punctuation_to_trim(text: &str) -> Vec<Range<usize>> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = Vec::new();
    for (k, &(i, c)) in chars.iter().enumerate() {
        let Some(cls) = punct_class(c) else { continue };
        let prev = k.checked_sub(1).and_then(|p| punct_class(chars[p].1));
        let next = chars.get(k + 1).and_then(|n| punct_class(n.1));
        let trim = match cls {
            Punct::Open => prev.is_some(),
            Punct::Close => matches!(next, Some(Punct::Close | Punct::Middle)),
            Punct::Middle => false,
        };
        if trim {
            out.push(i..i + c.len_utf8());
        }
    }
    out
}

/// The brush of a span in a paragraph of style `st`.
fn span_paint(s: &SpanState, st: &ParaStyle) -> Paint {
    Paint { color: if s.color != 0 { s.color } else { st.color }, bg: s.bg, gap: 0.0 }
}

/// Space between a Chinese / Japanese character and a Latin letter or digit next to it, in ems
/// of the paragraph's text: a quarter, as Word's "adjust space between Asian and Latin text" and
/// the Chinese layout requirements (W3C clreq) have it.
const CJK_GAP_EM: f32 = 0.25;

/// Where a gap goes between CJK and Latin text (CSS `text-autospace: ideograph-alpha
/// ideograph-numeric`): the character before each boundary, whose advance grows by the gap. Only
/// the display changes; the text and the caret stops stay as written. Not inside inline code (as
/// written) or a `#tag`, nor next to a superscript (a footnote number). With `Some(span)` the next character
/// is drawn differently (code, a link): the character's background / underline stops before
/// the gap.
fn cjk_latin_gaps(text: &str, spans: &[(R, SpanState)]) -> Vec<(R, Option<SpanState>)> {
    let span_at = |i: usize| {
        let k = spans.partition_point(|(r, _)| r.end <= i);
        spans.get(k).filter(|(r, _)| r.start <= i).map_or(SpanState::default(), |(_, s)| *s)
    };
    let mut out = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let Some(&(j, d)) = chars.peek() else { break };
        if !((is_ideograph(c) && is_latin_alnum(d)) || (is_latin_alnum(c) && is_ideograph(d))) {
            continue;
        }
        let (a, b) = (span_at(i), span_at(j));
        if (a.mono && b.mono) || (a.word && b.word) || a.sup != 0 || b.sup != 0 {
            continue;
        }
        let deco = |s: &SpanState| (s.bg, s.underline, s.strike);
        out.push((i..j, (deco(&a) != deco(&b)).then_some(a)));
    }
    out
}

/// Han, kana and bopomofo (not their punctuation, nor Hangul: Korean is written with spaces).
fn is_ideograph(c: char) -> bool {
    matches!(c as u32,
        0x3005..=0x3007 | 0x3021..=0x3029 | 0x3038..=0x303B // 々 〆 〇, Hangzhou numerals
        | 0x3041..=0x309F // hiragana
        | 0x30A1..=0x30FA | 0x30FC..=0x30FF // katakana (without ゠ and the middle dot ・)
        | 0x3105..=0x312F | 0x31A0..=0x31BF // bopomofo
        | 0x31F0..=0x31FF // katakana extension
        | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF // Han, compatibility ideographs
        | 0x20000..=0x3FFFF)
}

/// A letter or digit of a script written with spaces (Latin, Greek, Cyrillic, …): not full-width,
/// not Hangul, not ² or ①.
fn is_latin_alnum(c: char) -> bool {
    let u = c as u32;
    (c.is_alphabetic() || c.is_ascii_digit()) && u < 0x2E80 && !(0x1100..=0x11FF).contains(&u)
}

fn optical_size(size: f32) -> StyleProperty<'static, Paint> {
    StyleProperty::FontVariations(FontVariations::List(Cow::Owned(vec![FontVariation::new(Tag::new(b"opsz"), size)])))
}

/// Whether block `b` is or holds a table (in a list, a quote…).
fn block_has_table(b: &Block) -> bool {
    match &b.kind {
        BlockKind::Table { .. } => true,
        BlockKind::Quote { children, .. } | BlockKind::Callout { children, .. } => children.iter().any(block_has_table),
        BlockKind::List { items, .. } => items.iter().any(|i| i.children.iter().any(block_has_table)),
        _ => false,
    }
}

fn top_rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) -> Item {
    // Quarter circles approximated with cubic Béziers (k = 0.5523).
    let k = 0.5523 * r;
    Item::Path {
        ops: vec![
            PathOp::Move(x, y + h),
            PathOp::Line(x, y + r),
            PathOp::Cubic(x, y + r - k, x + r - k, y, x + r, y),
            PathOp::Line(x + w - r, y),
            PathOp::Cubic(x + w - r + k, y, x + w, y + r - k, x + w, y + r),
            PathOp::Line(x + w, y + h),
            PathOp::Close,
        ],
        color,
        fill: true,
        width: 0.0,
    }
}

pub(crate) fn ms(t0: Instant) -> f64 {
    t0.elapsed().as_secs_f64() * 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_source_mapping() {
        // "a**b**c" with markers hidden: display "abc"; the hidden '**' have no display position.
        let runs = vec![
            MapRun { disp: 0, src: 0, dlen: 1, slen: 1, atomic: false },
            MapRun { disp: 1, src: 3, dlen: 1, slen: 1, atomic: false },
            MapRun { disp: 2, src: 6, dlen: 1, slen: 1, atomic: false },
        ];
        assert_eq!(src_to_disp(&runs, 3), Some(1));
        assert_eq!(src_to_disp(&runs, 2), None);
        assert_eq!(src_to_disp_clamped(&runs, 2), 1);
        // Between 'a' and 'b': before the hidden markers.
        assert_eq!(disp_to_src(&runs, 1), 1);
        assert_eq!(disp_to_src(&runs, 3), 7);
        // A formula drawn as one box: before it is its start, after it is its end.
        let f = vec![
            MapRun { disp: 0, src: 0, dlen: 2, slen: 2, atomic: false },
            MapRun { disp: 2, src: 2, dlen: 3, slen: 7, atomic: true },
        ];
        assert_eq!(src_to_disp(&f, 9), Some(5));
        assert_eq!(disp_to_src(&f, 5), 9);
        assert_eq!(disp_to_src(&f, 2), 2);
    }

    /// While the mouse is held (`hold_reveal`), what is revealed stays as it was at the press:
    /// selecting into a paragraph with markers does not move its text under the pointer; the
    /// release reveals them (Obsidian). Without the hold the press reveals at once (as before).
    #[test]
    fn markers_wait_for_the_release() {
        let src = "start\n\nsee **bold** and [link](https://e.com/x) end\n";
        let setup = || {
            let mut e = Engine::new(false, 15.0);
            e.editable = true;
            e.set_text(src.into());
            e.set_selection(0, 0);
            e.layout(640.0);
            e
        };
        let x_of = |e: &mut Engine, needle: &str| {
            let at = src.find(needle).unwrap();
            e.range_rects(at, at + 1, 0.0, 1e6)[0]
        };
        let mut e = setup();
        let end0 = x_of(&mut e, "end");
        let b = x_of(&mut e, "old");
        e.hold_reveal(true);
        e.mouse_down(b.0 + 1.0, b.1 + b.3 / 2.0, 1, false);
        e.layout(640.0);
        assert_eq!(x_of(&mut e, "end").0, end0.0, "nothing revealed while the button is down");
        let l = x_of(&mut e, "ink");
        e.mouse_drag(l.0 + 1.0, l.1 + l.3 / 2.0);
        e.layout(640.0);
        assert_eq!(x_of(&mut e, "end").0, end0.0, "nor while dragging into a link");
        let (lo, hi) = e.ed.range();
        assert_eq!((lo, hi), (src.find("old").unwrap(), src.find("ink").unwrap()), "selected from the press to the pointer");
        e.hold_reveal(false);
        e.layout(640.0);
        assert!(x_of(&mut e, "end").0 > end0.0 + 20.0, "the release reveals the markers");
        assert_eq!(e.ed.range(), (lo, hi), "the selection stays");

        // Without the hold: revealed at the press.
        let mut e = setup();
        e.mouse_down(b.0 + 1.0, b.1 + b.3 / 2.0, 1, false);
        e.layout(640.0);
        assert!(x_of(&mut e, "end").0 > end0.0 + 5.0);

        // Typing ends the hold.
        let mut e = setup();
        e.hold_reveal(true);
        e.mouse_down(b.0 + 1.0, b.1 + b.3 / 2.0, 1, false);
        e.insert_text("x", None);
        e.layout(640.0);
        assert!(x_of(&mut e, "end").0 > end0.0 + 5.0);
    }

    /// A press anywhere in a cell's area puts the caret in that cell, also below a short cell's
    /// text when another cell of the row wraps to several lines (Perch, v0.32.0: it went into the tall one).
    #[test]
    fn a_press_in_a_cell_stays_in_that_cell() {
        let long = "很长很长的一段文字，在窄的宽度下会折成好几行，一直写下去，再写一些，还要更长一些才行";
        let src = format!("| a | b | c |\n|---|---|---|\n|   | {long} | x |\n| 1 | 2 | 3 |\n");
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        e.set_text(src.clone());
        e.layout(320.0);
        let p = e.placed.iter().find(|p| p.block.targets.iter().any(|t| t.kind == TargetKind::Cell)).expect("a table");
        let (py, cells): (f32, Vec<Target>) = (p.y, p.block.targets.iter().filter(|t| t.kind == TargetKind::Cell).cloned().collect());
        assert_eq!(cells.len(), 9);
        let (empty, tall, x) = (&cells[3], &cells[4], &cells[5]);
        assert!(tall.h > 60.0 && (empty.h - tall.h).abs() < 0.5, "the row is as tall as its tallest cell: {} / {}", empty.h, tall.h);
        let cx = e.content_x;
        let at = |t: &Target, fx: f32, fy: f32| (cx + t.x + t.w * fx, py + t.y + t.h * fy);
        let empty_at = src.find("|   |").unwrap() + 2;
        for (fx, fy) in [(0.5, 0.9), (0.1, 0.5), (0.9, 0.98), (0.5, 0.1)] {
            let (hx, hy) = at(empty, fx, fy);
            assert_eq!(e.hit(hx, hy).0, empty_at, "the empty cell at ({fx}, {fy})");
        }
        let (hx, hy) = at(x, 0.5, 0.9);
        assert_eq!(e.hit(hx, hy).0, src.find(" x ").unwrap() + 2, "below the short text of the last cell: its end");
        let (hx, hy) = at(tall, 0.5, 0.9);
        let p = e.hit(hx, hy).0;
        let start = src.find(long).unwrap();
        assert!(p > start + long.len() / 2 && p <= start + long.len(), "near the bottom of the tall cell: its last lines ({p})");
    }

    fn image_cmds(e: &mut Engine) -> Vec<crate::paint::MdCmd> {
        e.paint(0.0, 1e6);
        e.paint_buf.cmds.iter().filter(|c| c.kind == crate::paint::CMD_IMAGE).copied().collect()
    }

    #[test]
    fn images_are_laid_out_once_the_host_reports_a_size() {
        let mut e = Engine::new(false, 15.0);
        e.set_text("text\n\n![a cat](img/cat.png)\n\nmore ![[b.png|40]] inline\n".into());
        let h0 = e.layout(640.0);
        // Not answered yet: placeholders, no picture.
        assert!(image_cmds(&mut e).is_empty());
        let mut asked = Vec::new();
        while let Some((id, url)) = e.images.next_request() {
            asked.push((id, url.to_string()));
        }
        assert_eq!(asked, [(0, "img/cat.png".to_string()), (1, "b.png".to_string())]);
        // A picture wider than the column is shrunk keeping its proportions; `|40` sets the width.
        e.images.set_size(0, 2000.0, 1000.0);
        e.images.set_size(1, 80.0, 60.0);
        let h1 = e.layout(640.0);
        let cmds = image_cmds(&mut e);
        assert_eq!(cmds.len(), 2);
        let content_w = 640.0 - 2.0 * e.content_x;
        assert!((cmds[0].w - content_w).abs() < 0.5 && (cmds[0].h - content_w / 2.0).abs() < 0.5, "{:?}", cmds[0]);
        assert_eq!((cmds[1].w, cmds[1].h), (40.0, 30.0));
        assert!(h1 > h0 + 250.0, "{h0} → {h1}");
        // The image source ids are what the host gets in the command.
        assert_eq!((cmds[0].font, cmds[1].font), (0, 1));
        // Not loadable: placeholder again, no request repeated.
        e.images.set_size(0, 0.0, 0.0);
        e.layout(640.0);
        assert_eq!(image_cmds(&mut e).len(), 1);
        assert!(e.images.next_request().is_none());
    }

    #[test]
    fn parser_and_layout_bugs_degrade_to_plain_text() {
        std::panic::set_hook(Box::new(|_| {}));
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        // A layout bug in one block: that block is shown as its source, the others normally.
        e.set_text("# H\n\n**a** LAYOUT-PANIC-TEST\n\nb".into());
        let h = e.layout(600.0);
        assert!(h > 50.0 && e.placed.len() >= 3);
        let at = e.text.find("LAYOUT").unwrap();
        e.set_selection(at, at);
        assert!(e.caret().is_some(), "the plain block can still be edited");
        // A parser bug: the whole document as plain paragraphs, still editable.
        e.set_text("# H\n\nPARSE-PANIC-TEST *x*\n".into());
        assert!(e.doc.blocks.iter().all(|b| matches!(b.kind, BlockKind::Paragraph(_) | BlockKind::Blank { .. })));
        e.layout(600.0);
        e.set_selection(2, 2);
        e.insert_text("x", None);
        let _ = std::panic::take_hook();
    }

    #[test]
    fn closing_punctuation_never_starts_a_line_after_a_formula() {
        let mut e = Engine::new(false, 13.0);
        e.page = Page { top: 0.0, left: 0.0, bottom: 0.0, right: 0.0, max_width: 0.0 };
        let src = "和行内公式 $\\lim_{n\\to\\infty} a_n = A$，中英文 mixed 排版。再来一个 $x^2$）和 $y$。";
        e.set_text(src.into());
        let mut bad = Vec::new();
        for w in 120..420 {
            e.layout(w as f32);
            for punct in ["，", "）", "。"] {
                let p = src.find(&format!("${punct}")).unwrap() + 1;
                let f_start = src[..p - 1].rfind('$').unwrap();
                let f_end = e.range_rects(f_start, p, 0.0, 1e6);
                assert!(!f_end.is_empty(), "formula has rectangles");
                let pr = e.range_rects(p, p + punct.len(), 0.0, 1e6);
                if let (Some(a), Some(b)) = (f_end.last(), pr.first()) {
                    if b.1 > a.1 + 1.0 {
                        bad.push((w, punct));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "punctuation starts a line after a formula at widths {bad:?}");
    }

    #[test]
    fn merged_table_cells_never_break_layout_or_table_ops() {
        // Random grids of text, `<`, `^` and empty cells: laid out at every caret position, and
        // every table operation from every cell keeps a table with whole rows.
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut rnd = |k: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % k
        };
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        for _ in 0..60 {
            let (rows, cols) = (2 + rnd(4) as usize, 1 + rnd(4) as usize);
            let mut src = String::new();
            for r in 0..rows {
                src.push('|');
                for c in 0..cols {
                    let cell = match rnd(5) {
                        0 | 1 => format!("t{r}{c}"),
                        2 => "<".into(),
                        3 => "^".into(),
                        _ => String::new(),
                    };
                    src.push_str(&format!(" {cell} |"));
                }
                src.push('\n');
                if r == 0 {
                    src.push_str(&format!("|{}\n", "---|".repeat(cols)));
                }
            }
            for op in 1..=17u32 {
                e.set_text(src.clone());
                e.layout(300.0);
                let stops: Vec<usize> = e.doc.stops.iter().map(|r| r.start).collect();
                let p = stops[rnd(stops.len() as u64) as usize];
                e.set_selection(p, p);
                e.paint(0.0, 1e6);
                e.table_op(op);
                e.layout(300.0);
                e.paint(0.0, 1e6);
                let BlockKind::Table { aligns, rows: out, .. } = &e.doc.blocks[0].kind else { panic!("op {op} on {src:?}: {:?}", e.source()) };
                assert!(out.iter().all(|r| r.cells.len() == aligns.len()), "op {op} on {src:?}: {:?}", e.source());
                for k in 0..e.source().len() {
                    if e.source().is_char_boundary(k) && e.doc.stops.iter().any(|r| r.start <= k && k <= r.end) {
                        e.set_selection(k, k);
                        e.paint(0.0, 1e6);
                    }
                }
            }
        }
    }

    #[test]
    fn merged_table_cell_spans_its_columns_and_rows() {
        let mut e = Engine::new(false, 15.0);
        let src = "| a | b | c |\n|---|---|---|\n| WIDE | < | x |\n| TALL | y | z |\n| ^ | w | v |\n";
        e.set_text(src.into());
        e.layout(600.0);
        let x_of = |e: &mut Engine, s: &str| {
            let p = src.find(s).unwrap() + 1;
            e.range_rects(p, p + 1, 0.0, 1e6)[0].0
        };
        // WIDE starts like `a`; `x` is in the third column, like `c`; `w` under `y`.
        assert!((x_of(&mut e, " WIDE") - x_of(&mut e, " a ")).abs() < 1.0);
        assert!((x_of(&mut e, " x ") - x_of(&mut e, " c ")).abs() < 1.0);
        assert!((x_of(&mut e, " w ") - x_of(&mut e, " y ")).abs() < 1.0);
        assert!(x_of(&mut e, " y ") > x_of(&mut e, " WIDE") + 30.0);
        // No grid line runs through the merged cells: fewer line pieces than a plain table.
        let lines = |e: &mut Engine| {
            e.paint(0.0, 1e6);
            e.paint_buf.cmds.iter().filter(|c| c.kind == crate::paint::CMD_FILL_RECT && c.color == e.theme.table_border).count()
        };
        let merged = lines(&mut e);
        e.set_text(src.replace(" < ", " q ").replace(" ^ ", " r "));
        e.layout(600.0);
        let plain = lines(&mut e);
        assert!(merged > plain, "split lines: {merged} pieces vs {plain}");
    }

    #[test]
    fn read_only_selects_but_never_changes_the_text() {
        let mut e = Engine::new(false, 15.0);
        e.editable = false;
        let src = "- [ ] task with words\n\n$x^2$ and **bold**";
        e.set_text(src.into());
        e.layout(600.0);
        let sel_color = with_alpha(e.theme.accent, 0x40);
        // Clicking the checkbox does not tick it.
        let bx = e.range_rects(2, 5, 0.0, 1e6);
        let (cx, cy) = (e.content_x + 4.0, bx.first().map_or(30.0, |r| r.1 + r.3 / 2.0));
        e.mouse_down(cx, cy, 1, false);
        assert_eq!(e.source(), src);
        // Double-click selects a word, and the selection is drawn.
        let w = src.find("words").unwrap();
        let r = e.range_rects(w, w + 5, 0.0, 1e6)[0];
        e.mouse_down(r.0 + r.2 / 2.0, r.1 + r.3 / 2.0, 2, false);
        assert_eq!(e.selected_text(), "words");
        e.paint(0.0, 1e6);
        assert!(e.paint_buf.cmds.iter().any(|c| c.kind == crate::paint::CMD_FILL_RECT && c.color == sel_color));
        // Typing, deleting, undo and table / find edits do nothing.
        e.insert_text("x", None);
        e.command(crate::edit::cmd::DELETE_BACK);
        assert!(!e.undo());
        assert_eq!(e.source(), src);
        // Nothing is revealed: the formula stays a formula even with the selection in it.
        let f = src.find("$x").unwrap();
        e.set_selection(f + 1, f + 1);
        e.paint(0.0, 1e6);
        assert!(!e.placed.iter().any(|p| p.block.places.iter().any(|pl| pl.runs.iter().any(|r| !r.atomic && r.src + r.slen > f - p.src.start && r.src <= f - p.src.start && r.slen > 3))));
    }

    #[test]
    fn source_mode_shows_the_markdown_as_written() {
        let text = "# Title\n\nSome **bold** text ![p](a.png)\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```rust\nfn x() {}\n```\n";
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        e.set_text(text.into());
        e.layout(600.0);
        let live_h = e.doc_height;
        e.images.next_request();
        // Typed something, then switched: history, selection and text stay.
        e.set_selected_range_u16(text.len(), 0);
        e.insert_text("x", None);
        e.set_source_mode(true);
        assert!(e.source_view());
        let lines = e.text.lines().count() as f32;
        let line_h = 15.0 * 1.65;
        let (top, bottom) = (15.0 * 1.6, 15.0 * 2.0);
        assert!((e.doc_height - (top + lines * line_h + bottom)).abs() < line_h, "every line the same height: {} for {lines} lines", e.doc_height);
        assert!(e.doc_height != live_h);
        assert!(e.images.next_request().is_none(), "no pictures asked for in source mode");
        assert!(e.customs.next_request().is_none());
        // The caret may sit in markers the live view hides.
        e.set_selected_range_u16(1, 0);
        assert_eq!(e.selected_range_u16(), (1, 0));
        // Coloured: the heading's `#` in the marker colour, `fn` as a Rust keyword.
        e.paint(0.0, 1e6);
        let colors: Vec<u32> = e.paint_buf.cmds.iter().filter(|c| c.kind == crate::paint::CMD_GLYPHS).map(|c| c.color).collect();
        assert!(colors.contains(&e.theme.marker), "{colors:x?}");
        assert!(colors.contains(&e.theme.syntax[crate::highlight::Tok::Keyword as usize]));
        // The current line's background (selection empty).
        assert!(e.paint_buf.cmds.iter().any(|c| c.kind == crate::paint::CMD_FILL_RECT && c.color == e.theme.current_line));
        // The outline still reads the Markdown.
        assert_eq!(e.outline().len(), 1);
        // Tab types a tab; Shift+Tab takes it off again.
        let at = e.text.find("Some").unwrap();
        e.set_selected_range_u16(e.text[..at].encode_utf16().count(), 0);
        e.command(crate::edit::cmd::TAB);
        assert!(e.text.contains("\n\tSome"));
        e.command(crate::edit::cmd::BACKTAB);
        assert!(e.text.contains("\nSome"));
        // Back to the live view: still one change to undo (the typed x), text the same.
        e.set_source_mode(false);
        assert!(!e.source_view());
        assert!(e.undo() && e.undo() && e.undo() && e.text == text, "{:?}", e.text);
    }

    #[test]
    fn html_notes_are_source_only() {
        let mut e = Engine::new(false, 15.0);
        e.set_html_note(true);
        e.set_text("<h1>T</h1>\n<p>**not bold**</p>\n".into());
        e.layout(600.0);
        assert!(e.source_view() && e.outline().is_empty());
        e.set_source_mode(false);
        assert!(e.source_view(), "an HTML note has no live view");
        e.paint(0.0, 1e6);
        assert!(e.paint_buf.cmds.iter().any(|c| c.kind == crate::paint::CMD_GLYPHS && c.color == e.theme.syntax[crate::highlight::Tok::Tag as usize]));
    }

    #[test]
    fn wide_table_scrolls_to_its_last_column() {
        let cells: Vec<String> = (1..=8).map(|i| format!("这一格写了比较长的说明文字{i}")).collect();
        let md = format!(
            "| {} |\n|{}\n| {} |\n",
            (1..=8).map(|i| format!("第{i}列")).collect::<Vec<_>>().join(" | "),
            "---|".repeat(8),
            cells.join(" | ")
        );
        let mut e = Engine::new(false, 15.0);
        e.editable = false;
        e.reveal_markers = false;
        e.page = Page { top: 0.0, left: 0.0, bottom: 0.0, right: 0.0, max_width: 0.0 };
        e.set_text(md.clone());
        let h = e.layout(500.0);
        let i = md.find(&cells[7]).unwrap();
        let shown = |e: &mut Engine| !e.range_rects(i, i + cells[7].len(), -1e6, 1e6).is_empty();
        assert!(!shown(&mut e), "the last column starts hidden");
        assert!(e.scroll_table_at(200.0, h / 2.0, 3000.0), "the swipe is taken");
        assert!(shown(&mut e), "the last column shows after the swipe");
    }

    const CARD_TABLE: &str = "| 概念 | 提出者 | 年代 | 主要内容 |\n|---|---|---|---|\n| 剩余价值 | 马克思 | 1867 | 工人在剩余劳动时间里创造的、被资本家无偿占有的价值 |\n| 边际效用 | 杰文斯 |  | 消费者每增加一单位商品所得到的满足程度的增量 |\n";

    fn card_engine(editable: bool, cards: u8, width: f32) -> Engine {
        let mut e = Engine::new(false, 15.0);
        e.editable = editable;
        e.reveal_markers = editable;
        e.table_cards = cards;
        e.page = Page { top: 0.0, left: 0.0, bottom: 0.0, right: 0.0, max_width: 0.0 };
        e.set_text(format!("前面一段\n\n{CARD_TABLE}\n后面一段\n"));
        e.layout(width);
        e
    }

    #[test]
    fn wide_tables_on_narrow_columns_become_cards() {
        let md = format!("前面一段\n\n{CARD_TABLE}\n后面一段\n");
        let off = card_engine(false, 0, 320.0);
        assert!(off.placed.iter().any(|p| !p.block.scrolls.is_empty()), "without cards the table scrolls");
        let mut on = card_engine(false, 1, 320.0);
        assert!(on.placed.iter().all(|p| p.block.scrolls.is_empty()), "as cards nothing scrolls");
        // Every cell can be found (selected, searched) where it is drawn; the empty one is left out.
        for cell in ["剩余价值", "马克思", "1867", "无偿占有的价值", "杰文斯", "满足程度的增量"] {
            let i = md.find(cell).unwrap();
            let r = on.range_rects(i, i + cell.len(), -1e6, 1e6);
            assert!(!r.is_empty() && r.iter().all(|q| q.0 >= 0.0 && q.0 + q.2 <= 320.5), "{cell}: {r:?}");
        }
        // The headers are drawn once per card (two cards: four columns, minus the empty cell's).
        let card_h = on.doc_height;
        assert!(card_h > off.doc_height * 0.8, "cards are taller than one wide row ({card_h} vs {})", off.doc_height);
        // A wide column keeps its table; so does a document that never asks for cards.
        let wide = card_engine(false, 1, 900.0);
        assert!(wide.placed.iter().all(|p| p.block.scrolls.is_empty()) && wide.doc_height < card_h, "it fits at 900 pt: a table");
        // Tapping a cell puts the caret in it.
        let mut ed = card_engine(true, 1, 320.0);
        let i = md.find("杰文斯").unwrap();
        let q = ed.range_rects(i, i + 3, -1e6, 1e6)[0];
        ed.mouse_down(q.0 + 2.0, q.1 + q.3 / 2.0, 1, false);
        let at = ed.ed.focus;
        assert!(at >= i && at <= i + "杰文斯".len(), "tap at {at}, cell at {i}");
    }

    /// The user's report (2026-12-24): after editing a table on a phone it stayed a table, as the
    /// caret was still in it; and editing should keep the cards.
    #[test]
    fn a_card_table_stays_cards_while_it_is_edited() {
        let md = format!("前面一段\n\n{CARD_TABLE}\n后面一段\n");
        let mut e = card_engine(true, 1, 320.0);
        let cards = |e: &Engine| e.placed.iter().all(|p| p.block.scrolls.is_empty());
        assert!(cards(&e));
        let h = e.doc_height;
        // The caret in a cell, in a header, in an empty cell: the same cards, nothing moves.
        for at in [md.find("马克思").unwrap(), md.find("提出者").unwrap(), md.find("杰文斯 | ").unwrap() + "杰文斯 | ".len()] {
            e.set_selection(at, at);
            e.layout(320.0);
            assert!(cards(&e) && (e.doc_height - h).abs() < 0.1, "caret at {at}: {} vs {h}", e.doc_height);
            assert!(e.caret_problem().is_none(), "caret at {at}: {:?}", e.caret_problem());
        }
        e.insert_text("1871", None);
        e.layout(320.0);
        assert!(cards(&e) && e.source().contains("| 杰文斯 | 1871"), "typed into the empty cell: {}", e.source());
        // A reader leaves the empty cell out.
        assert!(card_engine(false, 1, 320.0).doc_height < h - 10.0);
    }

    #[test]
    fn presses_on_cards_reach_every_cell() {
        let md = format!("前面一段\n\n{CARD_TABLE}\n后面一段\n");
        let press = |x: f32, y: f32| {
            let mut e = card_engine(true, 1, 320.0);
            e.mouse_down(x, y, 1, false);
            e.ed.focus
        };
        let mut e = card_engine(true, 1, 320.0);
        let mut rect = |s: &str| {
            let i = md.find(s).unwrap();
            (i, i + s.len(), e.range_rects(i, i + s.len(), -1e6, 1e6)[0])
        };
        // The first card's header is the header cell; beside it the value.
        let (a, b, q) = rect("提出者");
        let p = press(q.0 + 2.0, q.1 + q.3 / 2.0);
        assert!(a <= p && p <= b, "the first card's header: {p}, cell {a}..{b}");
        // The second card repeats the header: a press there goes to the cell beside it.
        let (a, b, v) = rect("杰文斯");
        let p = press(q.0 + 2.0, v.1 + v.3 / 2.0);
        assert!(a <= p && p <= b, "the second card's header: {p}, cell {a}..{b}");
        // The empty cell, a line below.
        let p = press(v.0 + 10.0, v.1 + v.3 * 1.8);
        assert_eq!(p, md.find("杰文斯 | ").unwrap() + "杰文斯 | ".len(), "the empty cell");
    }

    #[test]
    fn down_and_up_walk_through_the_cards() {
        use crate::edit::cmd;
        let merged = "| 概念 | 提出者 | < | 主要内容 |\n|---|---|---|---|\n| 剩余价值 | 马克思 | < | 工人在剩余劳动时间里创造的、被资本家无偿占有的价值 |\n| ^ | 杰文斯 | ^ |  |\n| 边际 | ^ | 3 | 消费者每增加一单位商品所得到的满足程度的增量 |\n";
        for (table, width) in [(CARD_TABLE, 320.0), (merged, 320.0), (CARD_TABLE, 200.0), (merged, 200.0)] {
            let mut e = card_engine(true, 1, width);
            e.set_text(format!("前面一段\n\n{table}\n后面一段\n"));
            e.layout(width);
            for (from, key, to) in [(cmd::DOC_START, cmd::DOWN, "后面一段"), (cmd::DOC_END, cmd::UP, "前面一段")] {
                e.command(from);
                let want = e.source().find(to).unwrap();
                let mut n = 0;
                while !(want..=want + to.len()).contains(&e.ed.focus) && n < 60 {
                    e.command(key);
                    assert!(e.caret_problem().is_none(), "width {width}: {:?}", e.caret_problem());
                    n += 1;
                }
                assert!(n > 6 && n < 60, "width {width}: {n} presses to reach {to}, the caret at {}", e.ed.focus);
            }
        }
    }

    #[test]
    fn every_cell_of_random_cards_holds_the_caret() {
        // Random grids of text, `<`, `^`, empty and missing cells as cards, two widths (headers
        // beside and above the cells): the caret has its place at every stop, and a press where it
        // is drawn puts it back into the same cell.
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut rnd = |k: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % k
        };
        for round in 0..80 {
            let (rows, cols) = (2 + rnd(4) as usize, 3 + rnd(3) as usize);
            let mut src = String::new();
            for r in 0..rows {
                src.push('|');
                // (The last row may be short.)
                let n = if r > 0 && r + 1 == rows { 1 + rnd(cols as u64) as usize } else { cols };
                for c in 0..n {
                    let cell = match rnd(6) {
                        0 => format!("t{r}{c}"),
                        1 => format!("**格**子{r}{c}写了一段比较长的说明文字"),
                        2 => "<".into(),
                        3 => "^".into(),
                        4 => format!("表头或内容{r}{c}"),
                        _ => String::new(),
                    };
                    src.push_str(&format!(" {cell} |"));
                }
                src.push('\n');
                if r == 0 {
                    src.push_str(&format!("|{}\n", "---|".repeat(cols)));
                }
            }
            let width = if round % 2 == 0 { 320.0 } else { 200.0 };
            let mut e = card_engine(true, 2, width);
            e.set_text(src.clone());
            e.layout(width);
            if e.doc_height < 1.0 || !matches!(e.doc.blocks[0].kind, BlockKind::Table { .. }) {
                continue;
            }
            let cells: Vec<(Range<usize>, Merge)> = match &e.doc.blocks[0].kind {
                BlockKind::Table { rows, .. } => rows.iter().flat_map(|r| r.cells.iter().map(|c| (c.content.clone(), c.merge))).collect(),
                _ => unreachable!(),
            };
            for (cell, merge) in cells {
                for at in [cell.start, cell.end] {
                    e.set_selection(at, at);
                    e.layout(width);
                    assert!(e.placed.iter().all(|p| p.block.scrolls.is_empty()), "cards: {src:?}");
                    if e.ed.focus != at {
                        continue;
                    }
                    assert!(e.caret_problem().is_none(), "width {width}, {:?} in {src:?}", e.caret_problem());
                    let (x, y, _, h) = e.caret_rect(at, Affinity::Upstream).unwrap();
                    assert!((0.0..=width).contains(&x), "in the column: {x} at {at} in {src:?}");
                    e.mouse_down(x + 0.5, y + h / 2.0, 1, false);
                    if merge == Merge::No {
                        assert!(cell.start <= e.ed.focus && e.ed.focus <= cell.end, "a press at the caret of {cell:?} went to {} in {src:?}", e.ed.focus);
                    }
                }
            }
        }
    }

    #[test]
    fn controls_are_told_from_text() {
        let md = "# 标题\n\n正文\n\n> [!note]- 收起的\n> 内容\n\n<details><summary>更多</summary>\n\n里面\n\n</details>\n\n- [ ] 待办\n";
        let mut e = Engine::new(false, 15.0);
        e.page = Page { top: 0.0, left: 0.0, bottom: 0.0, right: 0.0, max_width: 0.0 };
        e.set_text(md.into());
        e.layout(400.0);
        // Every control found: a press there changes the view, not the text.
        let found = |e: &mut Engine| {
            let (mut n, mut y) = (Vec::new(), 1.0);
            while y < e.doc_height() {
                let hit = (0..100).any(|k| e.control_at(k as f32 * 4.0, y));
                if hit && n.last().is_none_or(|l: &f32| y - l > 6.0) {
                    n.push(y);
                } else if hit {
                    *n.last_mut().unwrap() = y;
                }
                y += 2.0;
            }
            n.len()
        };
        let reader = found(&mut e);
        assert!(reader >= 2, "the callout's and the details' arrows: {reader}");
        let i = md.find("正文").unwrap();
        let r = e.range_rects(i, i + 6, -1e6, 1e6)[0];
        assert!(!e.control_at(r.0 + 4.0, r.1 + r.3 / 2.0), "text is not a control");
        // An editor's checkbox is one.
        e.editable = true;
        e.layout(400.0);
        assert!(found(&mut e) > reader, "the checkbox too");
    }

    #[test]
    fn the_host_can_draw_the_selection() {
        let mut e = flat_engine("一行文字\n", 300.0);
        e.set_selection(0, 6);
        e.paint(0.0, 100.0);
        let with = e.paint_buf.cmds.len();
        e.host_selection = true;
        e.paint(0.0, 100.0);
        assert_eq!(e.paint_buf.cmds.len(), with - 1, "no rectangle for the selection");
    }

    fn flat_engine(md: &str, width: f32) -> Engine {
        let mut e = Engine::new(false, 15.0);
        e.page = Page { top: 0.0, left: 0.0, bottom: 0.0, right: 0.0, max_width: 0.0 };
        e.set_text(md.into());
        e.layout(width);
        e
    }

    #[test]
    fn right_to_left_blocks_put_markers_bars_and_first_columns_on_the_right() {
        let md = "- عنصر أول\n- item\n\n> اقتباس\n\n> quote\n\n1. أولا\n\n| الاسم | العمر |\n|---|---|\n| أحمد | 30 |\n\n- [ ] مهمة\n";
        let mut e = flat_engine(md, 600.0);
        e.ed.focus = md.len();
        e.relayout();
        let caret_x = |e: &mut Engine, s: &str| e.caret_rect(md.find(s).unwrap(), Affinity::Downstream).unwrap().0;
        // Text starts on the right in right-to-left blocks, on the left otherwise.
        assert!(caret_x(&mut e, "عنصر") > 500.0, "{}", caret_x(&mut e, "عنصر"));
        assert!(caret_x(&mut e, "item") < 100.0);
        assert!(caret_x(&mut e, "اقتباس") > 500.0 && caret_x(&mut e, "quote") < 100.0);
        // Bullets, the quote bar, the task box: on the right of right-to-left items.
        let items = |e: &Engine, s: &str| {
            let i = e.block_index(md.find(s).unwrap()).unwrap();
            e.placed[i].block.items.clone()
        };
        let bullet = |e: &Engine, s: &str| {
            items(e, s).iter().find_map(|it| match it {
                Item::Rect { x, w, radius, .. } if *radius > 0.0 && (*w - 2.0 * *radius).abs() < 0.01 && *w < 10.0 => Some(*x),
                _ => None,
            })
        };
        let first_bullet = bullet(&e, "عنصر").unwrap();
        assert!(first_bullet > 560.0, "bullet at {first_bullet}");
        let bars: Vec<f32> = ["اقتباس", "quote"]
            .iter()
            .map(|s| items(&e, s).iter().find_map(|it| if let Item::Rect { x, w, .. } = it { (*w == 3.0).then_some(*x) } else { None }).unwrap())
            .collect();
        assert!(bars[0] > 590.0 && bars[1] < 1.0, "{bars:?}");
        let task = e.placed[e.block_index(md.find("مهمة").unwrap()).unwrap()].block.targets.iter().find(|t| t.kind == TargetKind::Checkbox).map(|t| t.x).unwrap();
        assert!(task > 560.0, "task box at {task}");
        // The number of a right-to-left item: right of its text.
        let num = items(&e, "أولا").iter().rev().find_map(|it| if let Item::Glyphs { glyphs, .. } = it { glyphs.first().map(|g| g.x) } else { None }).unwrap();
        assert!(num > caret_x(&mut e, "أولا") - 5.0, "number at {num}");
        // The table: its first column on the right, against the right edge.
        assert!(caret_x(&mut e, "الاسم") > caret_x(&mut e, "العمر"));
        assert!(caret_x(&mut e, "الاسم") > 560.0);
    }

    #[test]
    fn the_documents_default_direction_rules_lines_without_letters() {
        let md = "123\n\nabc\n";
        let mut e = flat_engine(md, 600.0);
        let x = |e: &mut Engine, p: usize| e.caret_rect(p, Affinity::Downstream).unwrap().0;
        assert!(x(&mut e, 0) < 10.0);
        e.set_default_rtl(true);
        e.layout(600.0);
        assert!(x(&mut e, 0) > 560.0, "digits only: right to left in such a document");
        assert!(x(&mut e, md.find("abc").unwrap()) < 10.0, "a Latin paragraph still left to right");
    }

    #[test]
    fn arrows_follow_right_to_left_text_on_screen() {
        let md = "مرحبا بالعالم\n\nhello\n";
        let mut e = flat_engine(md, 600.0);
        e.editable = true;
        let start = 0;
        e.ed.anchor = start;
        e.ed.focus = start;
        e.relayout();
        // → in Arabic goes back (to the right); ← goes forward (further left on screen).
        e.command(crate::edit::cmd::LEFT);
        assert_eq!(e.ed.focus, "م".len());
        let x1 = e.caret_rect(e.ed.focus, Affinity::Downstream).unwrap().0;
        e.command(crate::edit::cmd::LEFT);
        let x2 = e.caret_rect(e.ed.focus, Affinity::Downstream).unwrap().0;
        assert!(x2 < x1, "← moves left on screen: {x1} → {x2}");
        e.command(crate::edit::cmd::RIGHT);
        e.command(crate::edit::cmd::RIGHT);
        assert_eq!(e.ed.focus, 0);
        // A Latin paragraph: as always.
        let h = md.find("hello").unwrap();
        e.ed.anchor = h;
        e.ed.focus = h;
        e.relayout();
        e.command(crate::edit::cmd::RIGHT);
        assert_eq!(e.ed.focus, h + 1);
    }

    #[test]
    fn a_wide_right_to_left_table_starts_at_its_first_column() {
        let cells: Vec<String> = (1..=8).map(|i| format!("خلية فيها نص طويل نوعا ما {i}")).collect();
        let md = format!("| {} |\n|{}\n| {} |\n", (1..=8).map(|i| format!("عمود {i}")).collect::<Vec<_>>().join(" | "), "---|".repeat(8), cells.join(" | "));
        let mut e = Engine::new(false, 15.0);
        e.editable = false;
        e.reveal_markers = false;
        e.page = Page { top: 0.0, left: 0.0, bottom: 0.0, right: 0.0, max_width: 0.0 };
        e.set_text(md.clone());
        let h = e.layout(500.0);
        let shown = |e: &mut Engine, s: &str| {
            let i = md.find(s).unwrap();
            e.range_rects(i, i + s.len(), -1e6, 1e6).iter().any(|r| r.0 >= 0.0 && r.0 + r.2 <= 500.5)
        };
        assert!(shown(&mut e, &cells[0]) && !shown(&mut e, &cells[7]), "the first column (on the right) shows first");
        assert!(e.scroll_table_at(200.0, h / 2.0, -3000.0), "a swipe to the left side is taken");
        assert!(shown(&mut e, &cells[7]), "the last column shows after it");
        assert!(!e.scroll_table_at(200.0, h / 2.0, -10.0), "already at the left end");
    }

    #[test]
    #[cfg(feature = "complex-scripts")]
    fn thai_lines_break_between_words() {
        let md = "ภาษาไทยไม่มีการเว้นวรรคระหว่างคำดังนั้นการตัดบรรทัดต้องใช้พจนานุกรมเพื่อหาขอบเขตของคำ\n";
        let mut e = flat_engine(md, 300.0);
        let first = e.caret_rect(0, Affinity::Downstream).unwrap();
        let last = e.caret_rect(md.len() - 1, Affinity::Upstream).unwrap();
        assert!(last.1 > first.1 + first.3 * 0.5, "the paragraph wraps: {first:?} {last:?}");
        assert!(e.range_rects(0, md.len() - 1, -1e6, 1e6).iter().all(|r| r.0 + r.2 <= 300.5), "nothing runs past the column");
    }

    #[test]
    fn attachments_are_offered_to_the_host() {
        use crate::custom::ATTACHMENT;
        let mut e = Engine::new(false, 15.0);
        e.set_text("[報告.pdf](:/abc)\n\n<video src=\"v.mp4\"></video>\n\ntext [a](b) not alone\n\n<audio controls>\n<source src=\"s.mp3\">\n</audio>\n".into());
        e.layout(600.0);
        assert!(e.customs.next_request().is_none(), "off by default");
        let h0 = e.doc_height;
        e.set_attachments(true);
        let mut asked = Vec::new();
        while let Some((id, en)) = e.customs.next_request() {
            assert_eq!(en.lang, ATTACHMENT);
            asked.push((id, en.source.clone()));
        }
        assert_eq!(asked.iter().map(|a| a.1.as_str()).collect::<Vec<_>>(), vec![":/abc\n報告.pdf", "v.mp4\nvideo", "s.mp3\naudio"]);
        // The PDF and the video are shown (100 pt), the audio stays as it is (0).
        e.customs.set_height(asked[0].0, 100.0);
        e.customs.set_height(asked[1].0, 100.0);
        e.customs.set_height(asked[2].0, 0.0);
        e.layout(600.0);
        let frames = e.custom_frames();
        assert_eq!(frames.len(), 2, "{frames:?}");
        assert!(frames[0].y > 0.0 && frames[0].h == 100.0);
        assert!(e.doc_height > h0 + 100.0, "{h0} → {}", e.doc_height);
        // The link line is still there to click and edit.
        assert!(e.link_at(frames[0].x + 5.0, frames[0].y - 10.0).is_some() || e.text.starts_with("[報告"));
    }

    #[test]
    fn tabs_show_as_spaces_to_the_next_stop() {
        let mut e = Engine::new(false, 15.0);
        // In code: a tab at line start lines up with four spaces; one after "ab" goes to column 4.
        e.set_text("```c\n\tx\n    y\nab\tz\nabcd\tw\n```\n\ttab in text\n".into());
        e.layout(600.0);
        let x_of = |e: &mut Engine, needle: &str| {
            let i = e.text.find(needle).unwrap();
            let u = e.text[..i].encode_utf16().count();
            e.first_rect_u16(u, 1).unwrap().0
        };
        let (tx, sy, az, aw) = (x_of(&mut e, "x\n"), x_of(&mut e, "y\n"), x_of(&mut e, "z\n"), x_of(&mut e, "w\n"));
        assert!((tx - sy).abs() < 0.5, "tab {tx} vs four spaces {sy}");
        assert!((az - tx).abs() < 0.5, "ab<tab> reaches column 4: {az} vs {tx}");
        assert!(aw > az + 1.0, "abcd<tab> goes on to column 8: {aw}");
        // Nothing is drawn for the tab (no missing-glyph box): only the letters' glyphs.
        e.paint(0.0, 1e6);
        let ids: Vec<u16> = e.paint_buf.glyph_ids.clone();
        assert!(!ids.contains(&0), "a .notdef glyph is drawn");
        // The caret steps over a tab as one character.
        let i = e.text.find("\tx").unwrap();
        let u = e.text[..i].encode_utf16().count();
        e.set_selected_range_u16(u, 0);
        e.command(crate::edit::cmd::RIGHT);
        assert_eq!(e.selected_range_u16(), (u + 1, 0));
    }

    #[test]
    fn theme_overrides_survive_theme_changes() {
        use crate::theme::keys;
        let mut e = Engine::new(false, 15.0);
        e.set_text("# H\n\n- a\n- b\n".into());
        let h0 = e.layout(600.0);
        e.set_theme_color(keys::TEXT, 0x1F1F_21FF);
        e.set_theme_value(keys::HEADING_SCALE_1, 1.4);
        e.set_theme_value(keys::LIST_INDENT, 16.0);
        let h1 = e.layout(600.0);
        assert!(h1 < h0, "smaller heading: {h0} → {h1}");
        e.paint(0.0, 1e6);
        assert!(e.paint_buf.cmds.iter().any(|c| c.kind == crate::paint::CMD_GLYPHS && c.color == 0x1F1F_21FF));
        // Switching to dark keeps the overrides; resetting drops them.
        e.set_theme(true, 15.0);
        assert_eq!((e.theme.text, e.theme.heading_scale[0], e.theme.list_indent), (0x1F1F_21FF, 1.4, 16.0));
        e.reset_theme_overrides();
        assert_eq!(e.theme.heading_scale[0], 2.0);
        assert_ne!(e.theme.text, 0x1F1F_21FF);
    }

    #[test]
    fn family_lists_survive_theme_changes_and_fonts_register() {
        use crate::theme::keys;
        let mut e = Engine::new(false, 15.0);
        e.set_text("Hello `code`\n".into());
        e.layout(600.0);
        e.set_theme_family(keys::FAMILY_BODY, "\"No Such Family\", sans-serif");
        e.set_theme_family(keys::FAMILY_MONO, "Menlo, monospace");
        e.layout(600.0);
        e.paint(0.0, 1e6);
        assert!(e.paint_buf.cmds.iter().any(|c| c.kind == crate::paint::CMD_GLYPHS), "text still drawn with an unknown family first");
        e.set_theme(true, 15.0);
        assert_eq!(&*e.theme.body_family, "\"No Such Family\", sans-serif");
        assert_eq!(&*e.theme.mono_family, "Menlo, monospace");
        // An empty list goes back to the built-in one; reset drops them all.
        e.set_theme_family(keys::FAMILY_MONO, "");
        assert!(e.theme.mono_family.contains("SF Mono"));
        e.reset_theme_overrides();
        assert!(e.theme.body_family.contains("system-ui"));
        // Not a font: nothing registered, nothing laid out again.
        let g = crate::fonts::generation();
        assert!(crate::fonts::register(vec![1, 2, 3, 4]).is_empty());
        assert_eq!(crate::fonts::generation(), g);
        // Every drawn glyph of a run has an outline (except spaces): what the web shell draws.
        let mut ops = Vec::new();
        let run = e.paint_buf.cmds.iter().find(|c| c.kind == crate::paint::CMD_GLYPHS).unwrap();
        let gid = e.paint_buf.glyph_ids[run.start as usize];
        assert!(crate::fonts::glyph_outline(e.fonts.get(run.font).unwrap(), gid, &mut ops), "glyph {gid} has no outline");
        assert!(matches!(ops[0], crate::paint::PathOp::Move(..)));
    }

    #[test]
    fn page_margins_and_column_width() {
        let mut e = Engine::new(false, 15.0);
        e.set_text("# H\n\ntext".into());
        let auto = e.layout(800.0);
        assert_eq!(e.content_x, 48.0);
        e.page = Page { top: 0.0, left: 0.0, bottom: 0.0, right: 0.0, max_width: 0.0 };
        let tight = e.layout(300.0);
        assert_eq!(e.content_x, 0.0);
        assert!(tight < auto, "no top / bottom space");
        // Height = top + content + bottom exactly.
        let content = tight;
        e.page = Page { top: 8.0, left: 8.0, bottom: 8.0, right: 8.0, max_width: 0.0 };
        assert!((e.layout(316.0) - (content + 16.0)).abs() < 0.01);
        // Caret / hit geometry follows the column (24 pt margins, at most 760, centred).
        e.page = Page { top: 24.0, left: 24.0, bottom: 24.0, right: 24.0, max_width: 760.0 };
        e.layout(1200.0);
        assert_eq!(e.content_x, 24.0 + (1152.0 - 760.0) / 2.0);
        let x0 = e.content_x;
        let r = e.range_rects(5, 9, 0.0, 1e6);
        assert!((r[0].0 - x0).abs() < 1.0, "{r:?}");
    }

    #[test]
    fn wiki_links_follow_the_hosts_answers() {
        let mut e = Engine::new(false, 15.0);
        let src = "[[书名#page=152]] [[缺失]] [[书名#page=152|别名]]";
        e.set_text(src.into());
        e.layout(640.0);
        let mut asked = Vec::new();
        while let Some((id, t)) = e.wikis.next_request() {
            asked.push((id, t.to_string()));
        }
        assert_eq!(asked.iter().map(|a| a.1.as_str()).collect::<Vec<_>>(), ["书名#page=152", "缺失"]);
        let colors = |e: &mut Engine| {
            e.paint(0.0, 1e6);
            e.paint_buf.cmds.iter().filter(|c| c.kind == crate::paint::CMD_GLYPHS).map(|c| (c.color, c.count)).collect::<Vec<_>>()
        };
        let before = colors(&mut e);
        e.wikis.set(asked[0].0, true, "p.152", "书名 · 第 152 页");
        e.wikis.set(asked[1].0, false, "", "");
        e.layout(640.0);
        let after = colors(&mut e);
        assert_ne!(before, after);
        assert!(after.iter().any(|c| c.0 == e.theme.muted), "missing target drawn grey");
        // The display override is used where no alias is written ("p.152" is 5 glyphs).
        assert!(after.iter().any(|c| c.0 == e.theme.link && c.1 == 5), "{after:?}");
    }

    #[test]
    fn later_engines_reuse_the_system_font_scan() {
        let _ = Engine::new(false, 15.0);
        let t0 = Instant::now();
        for _ in 0..20 {
            let mut e = Engine::new(false, 15.0);
            e.set_text("中文 **bold** $x^2$".into());
            e.layout(300.0);
        }
        let per = ms(t0) / 20.0;
        eprintln!("engine create + small layout: {per:.2} ms");
        assert!(per < 15.0, "{per:.1} ms per engine (create + small layout)");
    }

    #[test]
    fn caret_at_a_hidden_heading_marker_still_has_a_rectangle() {
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        e.reveal_markers = false;
        let src = "a\n\n## H\n\nb";
        e.set_text(src.into());
        e.layout(640.0);
        let at = src.find("## H").unwrap();
        e.set_selection(at, at);
        // The hidden `## ` is not a caret position: the caret goes to the heading's text.
        assert_eq!(e.ed.focus, at + 3);
        let caret = e.caret();
        assert!(caret.is_some(), "focus {} has no caret rectangle", e.ed.focus);
    }

    #[test]
    fn custom_blocks_take_the_height_the_host_reports() {
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        e.customs.register("anim");
        let src = "a\n\n```anim\nstep 1\nstep 2\n```\n\n```rust\nfn x() {}\n```\n\nb";
        e.set_text(src.into());
        e.layout(640.0);
        assert!(e.custom_frames().is_empty(), "not measured yet: placeholder only");
        let (id, lang, source, width) = e.customs.next_request().map(|(i, en)| (i, en.lang.clone(), en.source.clone(), en.width)).unwrap();
        assert_eq!((lang.as_str(), source.as_str()), ("anim", "step 1\nstep 2"));
        assert!(e.customs.next_request().is_none(), "```rust is an ordinary code block");
        e.customs.set_height(id, 200.0);
        e.layout(640.0);
        let f = e.custom_frames();
        assert_eq!(f.len(), 1);
        assert_eq!((f[0].id, f[0].w, f[0].h), (id, width, 200.0));
        assert_eq!(f[0].src, src.find("step 1").unwrap());
        assert_eq!(f[0].x, e.content_x);
        e.paint(0.0, 1e6);
        assert!(e.paint_buf.cmds.iter().any(|c| c.kind == crate::paint::CMD_CUSTOM && c.font == id));
        // Caret in the block: source above, the result below it.
        let top = f[0].y;
        e.set_selection(f[0].src, f[0].src);
        let g = e.custom_frames();
        assert!(g[0].y > top + 40.0, "{top} → {}", g[0].y);
        // Editing the source asks for a new measurement under a new id.
        e.insert_text("x", None);
        let next = e.customs.next_request().map(|(i, en)| (i, en.source.clone()));
        assert_eq!(next.map(|n| n.1), Some("xstep 1\nstep 2".to_string()));
    }

    #[test]
    fn custom_blocks_are_measured_again_on_request() {
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        e.customs.register("anim");
        e.set_text("```anim\nstep 1\n```\n\nbelow".into());
        e.layout(640.0);
        let (id, _) = e.customs.next_request().map(|(i, en)| (i, en.width)).unwrap();
        e.customs.set_height(id, 200.0);
        let tall = e.layout(640.0);
        // Folded: same source, asked again under the same id; the old height until answered.
        assert!(e.customs.remeasure(id));
        e.layout(640.0);
        assert_eq!(e.custom_frames()[0].h, 200.0, "keeps its height (and its view) while asked");
        assert_eq!(e.customs.next_request().map(|(i, _)| i), Some(id));
        e.customs.set_height(id, 30.0);
        let short = e.layout(640.0);
        let f = e.custom_frames();
        assert_eq!((f.len(), f[0].id, f[0].h), (1, id, 30.0));
        assert!((tall - short - 170.0).abs() < 0.5, "the text below moves up: {tall} → {short}");
    }

    #[test]
    fn front_matter_is_a_panel_until_the_caret_enters_it() {
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        let src = "---\ntitle: 笔记\ntags: [a, b]\n---\n\n# H\n";
        e.set_text(src.into());
        // Opening the document does not show the source: the caret starts after it.
        assert_eq!(e.ed.focus, src.find("# H").unwrap());
        let panel_h = e.layout(640.0);
        let BlockKind::FrontMatter { body, .. } = &e.doc.blocks[0].kind else { panic!() };
        let rows = crate::properties::rows(src, body);
        assert_eq!(rows.iter().map(|r| (r.key.as_str(), r.value.as_str())).collect::<Vec<_>>(), [("title", "笔记"), ("tags", "a, b")]);
        let at = src.find("title").unwrap();
        e.set_selection(at, at);
        assert!(e.doc_height() > panel_h, "source (4 lines) is taller than the 2-row panel");
        assert!(e.caret().is_some());
    }

    #[test]
    fn code_is_monospaced() {
        // Eight i and eight M are as wide in a code block and in inline code, whatever fonts the
        // platform has.
        let mut e = Engine::new(false, 15.0);
        let src = "```\niiiiiiii\nMMMMMMMM\n```\n\n`iiiiiiii` `MMMMMMMM`\n";
        e.set_text(src.into());
        e.layout(640.0);
        let x = |e: &mut Engine, p: usize| e.caret_rect(p, Affinity::Downstream).unwrap().0;
        let (a, b) = (src.find("iiii").unwrap(), src.find("MMMM").unwrap());
        let (wi, wm) = (x(&mut e, a + 8) - x(&mut e, a), x(&mut e, b + 8) - x(&mut e, b));
        assert!((wi - wm).abs() < 0.5, "code block: iiiiiiii {wi} vs MMMMMMMM {wm}");
        let (a, b) = (src.rfind("iiii").unwrap() - 4, src.rfind("MMMM").unwrap() - 4);
        let (wi, wm) = (x(&mut e, a + 8) - x(&mut e, a), x(&mut e, b + 8) - x(&mut e, b));
        assert!((wi - wm).abs() < 0.5, "inline code: iiiiiiii {wi} vs MMMMMMMM {wm}");
    }

    #[test]
    fn arrows_and_symbols_have_their_glyphs() {
        // ⟹ and friends: the text fonts (SF, SF Mono, Menlo, PingFang) lack them; the symbol fonts
        // after every family list must draw them, not a missing-glyph box.
        if !cfg!(target_os = "macos") {
            return; // which symbol fonts exist depends on the machine elsewhere
        }
        for src in ["a ⟹ b ⟸ c ⟺ d ⟶ e ⇒ f\n", "# a ⟹ b\n", "`a ⟹ b`\n", "```\na ⟹ b\n```\n", "| a ⟹ b |\n|---|\n"] {
            let mut e = Engine::new(false, 15.0);
            e.set_text(src.into());
            e.layout(640.0);
            e.paint(0.0, 1e6);
            let ids = &e.paint_buf.glyph_ids;
            let missing: Vec<String> = e
                .paint_buf
                .cmds
                .iter()
                .filter(|c| c.kind == crate::paint::CMD_GLYPHS)
                .filter(|c| ids[c.start as usize..(c.start + c.count) as usize].contains(&0))
                .map(|c| e.fonts.get(c.font).map_or("?".to_string(), |f| f.name.clone()))
                .collect();
            assert!(missing.is_empty(), "{src:?}: glyphs missing in fonts {missing:?}");
        }
    }

    #[test]
    fn chinese_has_its_glyphs_everywhere() {
        // Simplified characters in every kind of text: none drawn as a missing glyph (.notdef, id
        // 0), whichever fonts the platform has.
        let src = "# 标题内码\n\n正文内码 **粗体内码** *斜体内码* `代码内码` ==高亮内码==\n\n```\n代码块内码\n```\n\n| 表头内码 |\n|---|\n| 格子内码 |\n\n> 引用内码\n";
        let mut e = Engine::new(false, 15.0);
        e.set_text(src.into());
        e.layout(640.0);
        e.paint(0.0, 1e6);
        let ids = &e.paint_buf.glyph_ids;
        assert!(ids.len() > 40, "drawn: {}", ids.len());
        let missing: Vec<String> = e
            .paint_buf
            .cmds
            .iter()
            .filter(|c| c.kind == crate::paint::CMD_GLYPHS)
            .filter(|c| ids[c.start as usize..(c.start + c.count) as usize].contains(&0))
            .map(|c| e.fonts.get(c.font).map_or("?".to_string(), |f| f.name.clone()))
            .collect();
        assert!(missing.is_empty(), "glyphs missing in fonts {missing:?}");
    }

    #[test]
    fn a_highlight_over_two_lines_does_not_overlap_itself() {
        // Headings and table cells have a line height smaller than the font's ascent + descent.
        let long = "==选项B，“以经济建设为中心”回答正确的理由是什么呢请说明。选项C，“坚持四项基本原则”回答错误的理由==";
        for src in [format!("{long}\n"), format!("| 题目 |\n|---|\n| {long} |\n"), format!("### {long}\n")] {
            let mut e = Engine::new(false, 15.0);
            e.set_text(src.clone());
            e.layout(360.0);
            e.paint(0.0, 1e6);
            let bg = e.theme.highlight_bg;
            let rows: Vec<(f32, f32)> =
                e.paint_buf.cmds.iter().filter(|c| c.kind == crate::paint::CMD_FILL_RECT && c.color == bg).map(|c| (c.y, c.y + c.h)).collect();
            assert!(rows.len() >= 2, "{src:?} wraps: {rows:?}");
            for w in rows.windows(2) {
                assert!(w[0].1 <= w[1].0 + 0.01, "{src:?}: line rects overlap: {rows:?}");
            }
        }
    }

    #[test]
    fn cjk_latin_gaps_widen_only_the_display() {
        // x of the caret at `p` in `src` laid out read-only, with and without the gap.
        let x_at = |src: &str, p: usize, on: bool| {
            let mut e = Engine::new(false, 15.0);
            e.set_cjk_spacing(on);
            e.set_text(src.into());
            e.layout(640.0);
            e.caret_rect(p, Affinity::Downstream).unwrap_or_else(|| panic!("no caret at {p} in {src:?}")).0
        };
        let widened = |src: &str| {
            let end = src.find('\n').unwrap_or(src.len());
            x_at(src, end, true) - x_at(src, end, false)
        };
        let gap = 15.0 * CJK_GAP_EM;
        for (src, gaps) in [
            ("中文abc中文", 2.0),
            ("共2026年", 2.0),
            ("日本語とEnglish", 1.0),
            // Across hidden markers and into inline code.
            ("中**ab**中", 2.0),
            ("用`npm`安装", 2.0),
            // Already spaced, punctuation, full-width letters, Hangul, ²: nothing to add.
            ("中文 abc 中文", 0.0),
            ("中文，abc。", 0.0),
            ("中文ＡＢＣ", 0.0),
            ("한국어abc", 0.0),
            ("面积m²大", 1.0),
            // Next to a footnote number (superscript) and inside code: none.
            ("文字[^1]\n\n[^1]: 注", 0.0),
            ("`a中b`", 0.0),
            ("读 #读书2026", 0.0),
            ("```\n中a\n```", 0.0),
        ] {
            // Where to measure: after `a` in the code block, before the footnote number, before
            // the closing backtick (hidden markers have no position).
            let at = if src.starts_with("```") {
                src.find("a\n").map(|p| p + 1)
            } else if src.starts_with('`') {
                Some(src.len() - 1)
            } else {
                src.find("^1]").map(|p| p + 1)
            };
            let w = match at {
                Some(p) => x_at(src, p, true) - x_at(src, p, false),
                None => widened(src),
            };
            assert!((w - gaps * gap).abs() < 0.3, "{src:?}: widened by {w}, expected {gaps} gaps");
        }
        // Between the characters the caret still stops at each one.
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        e.set_cjk_spacing(true);
        e.set_text("中a".into());
        e.layout(640.0);
        let xs: Vec<f32> = (0..=4).filter(|p| [0, 3, 4].contains(p)).map(|p| e.caret_rect(p, Affinity::Downstream).unwrap().0).collect();
        assert!(xs[0] < xs[1] && xs[1] < xs[2], "{xs:?}");
        // The code pill keeps its width: the gap after it is blank.
        let pill = |on: bool| {
            let mut e = Engine::new(false, 15.0);
            e.set_cjk_spacing(on);
            e.set_text("用`npm`安装".into());
            e.layout(640.0);
            e.placed[0]
                .block
                .items
                .iter()
                .find_map(|it| match it {
                    Item::Rect { w, radius, .. } if *radius == 4.0 => Some(*w),
                    _ => None,
                })
                .expect("pill")
        };
        assert!((pill(true) - pill(false)).abs() < 0.01, "{} vs {}", pill(true), pill(false));
    }

    #[test]
    fn caret_in_an_image_shows_its_source_above_the_picture() {
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        let src = "a\n\n![cat](c.png)\n\nb";
        e.set_text(src.into());
        e.layout(640.0);
        while let Some((id, _)) = e.images.next_request() {
            e.images.set_size(id, 300.0, 200.0);
        }
        e.layout(640.0);
        let pic = image_cmds(&mut e)[0];
        // Caret at the end of the image source: the source line, then the picture below it.
        let end = src.find(".png)").unwrap() + 5;
        e.set_selection(end, end);
        let caret = e.caret().unwrap();
        let shown = image_cmds(&mut e)[0];
        assert!(caret.1 + caret.3 <= shown.y + 0.5, "caret {caret:?}, picture {shown:?}");
        assert!(shown.y > pic.y + 10.0);
        assert!(caret.3 < 40.0, "the caret is a text line, not the picture's height: {caret:?}");
    }
}
