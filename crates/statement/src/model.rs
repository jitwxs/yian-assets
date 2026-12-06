/// 一份结单的全部内容。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Statement {
    /// 页眉左侧和文档标题里的名字，例如「屹安资产」。
    pub brand: String,
    pub title: String,
    /// 标题下面的一行，例如「截至 2026-12-05」。
    pub subtitle: String,
    /// 标题下的键值对，两列排开。
    pub meta: Vec<(String, String)>,
    pub sections: Vec<Section>,
    /// 页脚左侧，例如「生成于 2026-12-05 20:10」。
    pub footer: String,
    /// 涨、跌的颜色（RGB），由调用方按用户的偏好给出。
    pub rise: [u8; 3],
    pub fall: [u8; 3],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Section {
    pub title: String,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// 一排大数字，最多四个。
    Metrics(Vec<Metric>),
    Table(Table),
    Chart(Chart),
    Bars(Vec<Bar>),
    /// 小标题。
    Heading(String),
    /// 一段说明文字，自动换行。
    Note(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Neutral,
    Rise,
    Fall,
    Muted,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Metric {
    pub label: String,
    pub value: String,
    pub note: Option<String>,
    pub tone: Tone,
}

impl Metric {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            note: None,
            tone: Tone::Neutral,
        }
    }

    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }

    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub title: String,
    pub align: Align,
    /// 相对宽度，按所有列的和折算。
    pub weight: f32,
}

impl Column {
    pub fn left(title: impl Into<String>, weight: f32) -> Self {
        Self {
            title: title.into(),
            align: Align::Left,
            weight,
        }
    }

    pub fn right(title: impl Into<String>, weight: f32) -> Self {
        Self {
            title: title.into(),
            align: Align::Right,
            weight,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    pub text: String,
    pub tone: Tone,
}

impl Cell {
    pub fn toned(text: impl Into<String>, tone: Tone) -> Self {
        Self {
            text: text.into(),
            tone,
        }
    }
}

impl From<&str> for Cell {
    fn from(text: &str) -> Self {
        Self::toned(text, Tone::Neutral)
    }
}

impl From<std::borrow::Cow<'_, str>> for Cell {
    fn from(text: std::borrow::Cow<'_, str>) -> Self {
        Self::toned(text, Tone::Neutral)
    }
}

impl From<String> for Cell {
    fn from(text: String) -> Self {
        Self::toned(text, Tone::Neutral)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Cell>>,
    /// 合计行，画在表尾，加粗。
    pub total: Option<Vec<Cell>>,
}

/// 折线图：`values` 等距排开，`ticks` 给出纵轴的刻度（升序，首尾即纵轴范围）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chart {
    pub values: Vec<f64>,
    pub ticks: Vec<(f64, String)>,
    /// 横轴文字：位置（0 到 1）和内容。
    pub x_labels: Vec<(f32, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub label: String,
    /// 0 到 1。
    pub fraction: f32,
    pub value: String,
}
