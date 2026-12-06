use rust_i18n::t;
use std::sync::Arc;

use krilla::text::Font;

/// 结单用的字体：一个同时含中文和拉丁字母的字体。
#[derive(Clone)]
pub struct Fonts {
    pub(crate) font: Font,
    data: Arc<Vec<u8>>,
    index: u32,
}

const FAMILIES: &[&str] = &[
    "PingFang SC",
    "Microsoft YaHei",
    "Noto Sans CJK SC",
    "Noto Sans SC",
    "Source Han Sans SC",
    "WenQuanYi Micro Hei",
    "Hiragino Sans GB",
    "SimHei",
];

impl Fonts {
    /// 从系统字体里找一个能显示中文的。
    pub fn system() -> Result<Self, String> {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        for family in FAMILIES {
            let query = fontdb::Query {
                families: &[fontdb::Family::Name(family)],
                ..fontdb::Query::default()
            };
            let Some(id) = db.query(&query) else { continue };
            let loaded = db.with_face_data(id, |data, index| (data.to_vec(), index));
            if let Some((data, index)) = loaded
                && let Some(fonts) = Self::from_bytes(data, index)
                && fonts.covers("结单資產")
            // i18n-ignore：简繁都要能显示
            {
                return Ok(fonts);
            }
        }
        Err(t!("statement.no_font").into_owned())
    }

    /// 用给定的字体文件（测试或自带字体用）。
    pub fn from_bytes(data: Vec<u8>, index: u32) -> Option<Self> {
        ttf_parser::Face::parse(&data, index).ok()?;
        let font = Font::new(data.clone().into(), index)?;
        Some(Self {
            font,
            data: Arc::new(data),
            index,
        })
    }

    fn covers(&self, text: &str) -> bool {
        ttf_parser::Face::parse(&self.data, self.index)
            .is_ok_and(|face| text.chars().all(|c| face.glyph_index(c).is_some()))
    }

    /// 文字在字号 `size`（pt）下的宽度。
    pub fn width(&self, text: &str, size: f32) -> f32 {
        let Ok(face) = ttf_parser::Face::parse(&self.data, self.index) else {
            return text.chars().count() as f32 * size;
        };
        let units = f32::from(face.units_per_em());
        text.chars()
            .map(|c| {
                face.glyph_index(c)
                    .and_then(|glyph| face.glyph_hor_advance(glyph))
                    .map_or(0.6, |advance| f32::from(advance) / units)
            })
            .sum::<f32>()
            * size
    }

    /// 超过 `max` 宽就截断，末尾补「…」。
    pub fn fit(&self, text: &str, size: f32, max: f32) -> String {
        if self.width(text, size) <= max {
            return text.to_owned();
        }
        let mut out = String::new();
        for c in text.chars() {
            out.push(c);
            if self.width(&out, size) + self.width("…", size) > max {
                out.pop();
                break;
            }
        }
        out.push('…');
        out
    }

    /// 按宽度折行。
    pub fn wrap(&self, text: &str, size: f32, max: f32) -> Vec<String> {
        let mut lines = Vec::new();
        for paragraph in text.split('\n') {
            let mut line = String::new();
            for c in paragraph.chars() {
                line.push(c);
                if self.width(&line, size) > max && line.chars().count() > 1 {
                    line.pop();
                    lines.push(std::mem::take(&mut line));
                    line.push(c);
                }
            }
            lines.push(line);
        }
        lines
    }
}
