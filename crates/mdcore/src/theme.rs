//! Colours (0xRRGGBBAA) and font stacks. Light/dark follow GitHub's Markdown palette.

use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Theme {
    pub dark: bool,
    pub base_size: f32,
    /// CSS-style family lists (`"Inter", "Noto Sans SC", sans-serif`); the host can replace them
    /// (`keys::FAMILY_BODY` / `FAMILY_MONO`), e.g. with web fonts it registered.
    pub body_family: Arc<str>,
    pub mono_family: Arc<str>,
    pub bg: u32,
    pub text: u32,
    pub muted: u32,
    pub link: u32,
    pub code_bg: u32,
    pub code_block_bg: u32,
    pub quote_bar: u32,
    pub rule: u32,
    pub table_border: u32,
    pub table_header_bg: u32,
    pub table_stripe: u32,
    pub highlight_bg: u32,
    pub error: u32,
    pub accent: u32,
    /// Revealed Markdown markers (`**`, `#`, `[]()`) around the caret.
    pub marker: u32,
    /// Find matches.
    pub find_bg: u32,
    /// Source mode: the caret's line.
    pub current_line: u32,
    /// Code colours, indexed by `highlight::Tok`.
    pub syntax: [u32; crate::highlight::TOK_KINDS],
    /// Heading sizes as multiples of the text size, levels 1–6.
    pub heading_scale: [f32; 6],
    /// Space above a heading, in multiples of the text size, levels 1–6.
    pub heading_gap: [f32; 6],
    /// Indent of each list level in points; 0 = by marker kind (bullets 1.4, numbers 1.9 × text size).
    pub list_indent: f32,
}

/// Keys of `Engine::set_theme_color` / `set_theme_value` (and the C interface).
pub mod keys {
    pub const TEXT: u32 = 1;
    pub const MUTED: u32 = 2;
    pub const LINK: u32 = 3;
    pub const MARKER: u32 = 4;
    pub const CODE_BLOCK_BG: u32 = 5;
    pub const CODE_BG: u32 = 6;
    pub const QUOTE_BAR: u32 = 7;
    pub const TABLE_BORDER: u32 = 8;
    pub const TABLE_HEADER_BG: u32 = 9;
    pub const BACKGROUND: u32 = 10;
    pub const ACCENT: u32 = 11;
    pub const HIGHLIGHT_BG: u32 = 12;
    pub const RULE: u32 = 13;
    pub const ERROR: u32 = 14;
    pub const FIND_BG: u32 = 15;
    pub const TABLE_STRIPE: u32 = 16;
    pub const CURRENT_LINE: u32 = 17;
    /// 101–106: heading size multiple, levels 1–6.
    pub const HEADING_SCALE_1: u32 = 101;
    /// 111–116: space above a heading (× text size), levels 1–6.
    pub const HEADING_GAP_1: u32 = 111;
    pub const LIST_INDENT: u32 = 120;
    /// Font family lists (`md_theme_set_family`).
    pub const FAMILY_BODY: u32 = 1;
    pub const FAMILY_MONO: u32 = 2;
}

impl Theme {
    pub fn new(dark: bool, base_size: f32) -> Self {
        let body_family: Arc<str> = Arc::from("system-ui, \"PingFang SC\", \"Noto Sans CJK SC\", \"Microsoft YaHei\", sans-serif");
        // Chinese in code: PingFang on Apple (before `monospace`, which has none); elsewhere a
        // Chinese family after `monospace` (Latin stays monospaced). Without one, Android's font
        // fallback may pick a Traditional Chinese font that lacks simplified characters (HyperOS:
        // MiSans TC drew 内 and 码 as nothing). Android's monospaced font by name: fontique does
        // not map the generic `monospace` there yet (it fell back to Roboto).
        let mono_family: Arc<str> = Arc::from("\"SF Mono\", Menlo, Consolas, \"PingFang SC\", \"Droid Sans Mono\", monospace, \"Noto Sans CJK SC\", \"Microsoft YaHei\"");
        if dark {
            Self {
                dark,
                base_size,
                body_family: body_family.clone(),
                mono_family: mono_family.clone(),
                bg: 0x0D11_17FF,
                text: 0xE6ED_F3FF,
                muted: 0x9198_A1FF,
                link: 0x4493_F8FF,
                code_bg: 0x656C_7640,
                code_block_bg: 0x151B_23FF,
                quote_bar: 0x3D44_4DFF,
                rule: 0x3D44_4DFF,
                table_border: 0x3D44_4DFF,
                table_header_bg: 0x151B_23FF,
                table_stripe: 0xFFFF_FF08,
                highlight_bg: 0xBB80_0966,
                error: 0xF851_49FF,
                accent: 0x4493_F8FF,
                marker: 0x6E76_81FF,
                find_bg: 0xD299_2266,
                current_line: 0xFFFF_FF0C,
                // keyword, string, number, comment, type, function, meta, tag, attr, variable, inserted, deleted
                syntax: [
                    0xFF7B_72FF, 0xA5D6_FFFF, 0x79C0_FFFF, 0x8B94_9EFF, 0xFFA6_57FF, 0xD2A8_FFFF,
                    0xD2A8_FFFF, 0x7EE7_87FF, 0x79C0_FFFF, 0xFFA6_57FF, 0x7EE7_87FF, 0xFFA1_98FF,
                ],
                heading_scale: [2.0, 1.5, 1.25, 1.0, 0.875, 0.85],
                heading_gap: [1.5, 1.5, 1.2, 1.2, 1.2, 1.2],
                list_indent: 0.0,
            }
        } else {
            Self {
                dark,
                base_size,
                body_family,
                mono_family,
                bg: 0xFFFF_FFFF,
                text: 0x1F23_28FF,
                muted: 0x5963_6EFF,
                link: 0x0969_DAFF,
                code_bg: 0x818B_9826,
                code_block_bg: 0xF6F8_FAFF,
                quote_bar: 0xD1D9_E0FF,
                rule: 0xD1D9_E0FF,
                table_border: 0xD1D9_E0FF,
                table_header_bg: 0xF6F8_FAFF,
                table_stripe: 0x0000_0006,
                highlight_bg: 0xFFE5_6699,
                error: 0xD124_2FFF,
                accent: 0x0969_DAFF,
                marker: 0x8C95_9FFF,
                find_bg: 0xFFC1_0766,
                current_line: 0x0000_0009,
                syntax: [
                    0xCF22_2EFF, 0x0A30_69FF, 0x0550_AEFF, 0x6E77_81FF, 0x9538_00FF, 0x8250_DFFF,
                    0x6639_BAFF, 0x1163_29FF, 0x0550_AEFF, 0x9538_00FF, 0x1163_29FF, 0x8207_1EFF,
                ],
                heading_scale: [2.0, 1.5, 1.25, 1.0, 0.875, 0.85],
                heading_gap: [1.5, 1.5, 1.2, 1.2, 1.2, 1.2],
                list_indent: 0.0,
            }
        }
    }

    /// Applies host overrides (see `keys`); unknown keys are ignored.
    pub fn apply(&mut self, colors: &[(u32, u32)], values: &[(u32, f32)]) {
        for &(k, c) in colors {
            let slot = match k {
                keys::TEXT => &mut self.text,
                keys::MUTED => &mut self.muted,
                keys::LINK => &mut self.link,
                keys::MARKER => &mut self.marker,
                keys::CODE_BLOCK_BG => &mut self.code_block_bg,
                keys::CODE_BG => &mut self.code_bg,
                keys::QUOTE_BAR => &mut self.quote_bar,
                keys::TABLE_BORDER => &mut self.table_border,
                keys::TABLE_HEADER_BG => &mut self.table_header_bg,
                keys::BACKGROUND => &mut self.bg,
                keys::ACCENT => &mut self.accent,
                keys::HIGHLIGHT_BG => &mut self.highlight_bg,
                keys::RULE => &mut self.rule,
                keys::ERROR => &mut self.error,
                keys::FIND_BG => &mut self.find_bg,
                keys::TABLE_STRIPE => &mut self.table_stripe,
                keys::CURRENT_LINE => &mut self.current_line,
                _ => continue,
            };
            *slot = c;
        }
        for &(k, v) in values {
            match k {
                101..=106 => self.heading_scale[(k - 101) as usize] = v.max(0.1),
                111..=116 => self.heading_gap[(k - 111) as usize] = v.max(0.0),
                keys::LIST_INDENT => self.list_indent = v.max(0.0),
                _ => {}
            }
        }
    }

    /// Applies host font family lists (`keys::FAMILY_*`); an empty list keeps the built-in one.
    pub fn apply_families(&mut self, families: &[(u32, Arc<str>)]) {
        for (k, f) in families {
            if f.trim().is_empty() {
                continue;
            }
            match *k {
                keys::FAMILY_BODY => self.body_family = f.clone(),
                keys::FAMILY_MONO => self.mono_family = f.clone(),
                _ => {}
            }
        }
    }

    /// Obsidian callout colours by type.
    pub fn callout_color(&self, kind: &str) -> u32 {
        let (light, dark) = match kind {
            "tip" | "hint" | "important" | "success" | "check" | "done" => (0x1A7F_37FF, 0x3FB9_50FF),
            "warning" | "caution" | "attention" => (0x9A67_00FF, 0xD299_22FF),
            "danger" | "error" | "bug" | "failure" | "fail" | "missing" => (0xCF22_2EFF, 0xF851_49FF),
            "example" => (0x8250_DFFF, 0xAB7D_F8FF),
            "quote" | "cite" => (0x5963_6EFF, 0x9198_A1FF),
            "question" | "help" | "faq" => (0xBC4C_00FF, 0xDB6D_28FF),
            "abstract" | "summary" | "tldr" => (0x1B7C_83FF, 0x39C5_CFFF),
            _ => (0x0969_DAFF, 0x4493_F8FF),
        };
        if self.dark { dark } else { light }
    }
}

pub fn with_alpha(c: u32, a: u8) -> u32 {
    (c & 0xFFFF_FF00) | a as u32
}
