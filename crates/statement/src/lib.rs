//! 结单：把一份已经排好内容的报告画成 PDF。
//!
//! 这个 crate 不认识账本。调用方把内容整理成 [`Statement`]（章节、指标、表格、折线图、
//! 条形图、说明文字），这里负责分页、排版和输出。金额和日期都已经是调用方格式化好的文字。
//!
//! 文字用系统里的中文字体，找不到时 [`Fonts::system`] 返回错误，不会输出一份缺字的 PDF。

rust_i18n::i18n!("locales", fallback = "en");

mod fonts;
mod layout;
mod model;
mod render;

pub use fonts::Fonts;
pub use model::{Align, Bar, Block, Cell, Chart, Column, Metric, Section, Statement, Table, Tone};
pub use render::{page_count, pdf};
