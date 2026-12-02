//! Colours (0xRRGGBBAA) and font stacks. Light/dark follow GitHub's Markdown palette.

#[derive(Clone, Debug)]
pub struct Theme {
    pub dark: bool,
    pub base_size: f32,
    pub body_family: &'static str,
    pub mono_family: &'static str,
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
    /// Code colours, indexed by `highlight::Tok`.
    pub syntax: [u32; crate::highlight::TOK_KINDS],
}

impl Theme {
    pub fn new(dark: bool, base_size: f32) -> Self {
        let body_family = "system-ui, \"PingFang SC\", \"Noto Sans CJK SC\", \"Microsoft YaHei\", sans-serif";
        let mono_family = "\"SF Mono\", Menlo, Consolas, \"PingFang SC\", monospace";
        if dark {
            Self {
                dark,
                base_size,
                body_family,
                mono_family,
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
                // keyword, string, number, comment, type, function, meta, tag, attr, variable, inserted, deleted
                syntax: [
                    0xFF7B_72FF, 0xA5D6_FFFF, 0x79C0_FFFF, 0x8B94_9EFF, 0xFFA6_57FF, 0xD2A8_FFFF,
                    0xD2A8_FFFF, 0x7EE7_87FF, 0x79C0_FFFF, 0xFFA6_57FF, 0x7EE7_87FF, 0xFFA1_98FF,
                ],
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
                syntax: [
                    0xCF22_2EFF, 0x0A30_69FF, 0x0550_AEFF, 0x6E77_81FF, 0x9538_00FF, 0x8250_DFFF,
                    0x6639_BAFF, 0x1163_29FF, 0x0550_AEFF, 0x9538_00FF, 0x1163_29FF, 0x8207_1EFF,
                ],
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
