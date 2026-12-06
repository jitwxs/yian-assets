//! 把内容排到一页页上：只产生绘制指令，不碰 PDF。

use crate::fonts::Fonts;
use crate::model::{Align, Bar, Block, Cell, Chart, Metric, Section, Statement, Table, Tone};

pub(crate) const PAGE_W: f32 = 595.28;
pub(crate) const PAGE_H: f32 = 841.89;
const MARGIN: f32 = 44.0;
const TOP: f32 = 64.0;
const BOTTOM: f32 = PAGE_H - 54.0;
const WIDTH: f32 = PAGE_W - MARGIN * 2.0;

pub(crate) type Rgb = [u8; 3];

const INK: Rgb = [0x2a, 0x33, 0x42];
const MUTED: Rgb = [0x6b, 0x76, 0x86];
const LINE: Rgb = [0xdd, 0xe2, 0xea];
const CARD: Rgb = [0xf3, 0xf5, 0xf8];
const ZEBRA: Rgb = [0xf8, 0xf9, 0xfb];
const ACCENT: Rgb = [0x24, 0x58, 0xa6];

#[derive(Clone, Debug)]
pub(crate) enum Op {
    Text {
        x: f32,
        y: f32,
        size: f32,
        text: String,
        color: Rgb,
        bold: bool,
    },
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: Rgb,
        opacity: f32,
    },
    Line {
        from: (f32, f32),
        to: (f32, f32),
        color: Rgb,
        width: f32,
    },
    /// 折线；`fill` 为真时闭合到 `base` 线并填充。
    Poly {
        points: Vec<(f32, f32)>,
        color: Rgb,
        width: f32,
        fill_to: Option<f32>,
    },
}

pub(crate) struct Layout<'a> {
    fonts: &'a Fonts,
    statement: &'a Statement,
    pub pages: Vec<Vec<Op>>,
    y: f32,
}

pub(crate) fn lay_out(statement: &Statement, fonts: &Fonts) -> Vec<Vec<Op>> {
    let mut layout = Layout {
        fonts,
        statement,
        pages: vec![Vec::new()],
        y: TOP,
    };
    layout.cover();
    for section in &statement.sections {
        layout.section(section);
    }
    layout.pages
}

impl Layout<'_> {
    fn ops(&mut self) -> &mut Vec<Op> {
        self.pages.last_mut().expect("at least one page")
    }

    fn page_break(&mut self) {
        self.pages.push(Vec::new());
        self.y = TOP;
    }

    fn ensure(&mut self, height: f32) {
        if self.y + height > BOTTOM && self.y > TOP + 1.0 {
            self.page_break();
        }
    }

    fn tone(&self, tone: Tone) -> Rgb {
        match tone {
            Tone::Neutral => INK,
            Tone::Rise => self.statement.rise,
            Tone::Fall => self.statement.fall,
            Tone::Muted => MUTED,
        }
    }

    fn text(&mut self, x: f32, y: f32, size: f32, text: &str, color: Rgb, bold: bool) {
        if text.is_empty() {
            return;
        }
        self.ops().push(Op::Text {
            x,
            y,
            size,
            text: text.to_owned(),
            color,
            bold,
        });
    }

    fn text_right(&mut self, right: f32, y: f32, size: f32, text: &str, color: Rgb, bold: bool) {
        let x = right - self.fonts.width(text, size);
        self.text(x, y, size, text, color, bold);
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Rgb) {
        self.ops().push(Op::Rect {
            x,
            y,
            w,
            h,
            color,
            opacity: 1.0,
        });
    }

    fn line(&mut self, from: (f32, f32), to: (f32, f32), color: Rgb, width: f32) {
        self.ops().push(Op::Line {
            from,
            to,
            color,
            width,
        });
    }

    fn cover(&mut self) {
        let statement = self.statement;
        self.text(MARGIN, self.y + 24.0, 26.0, &statement.title, INK, true);
        self.y += 40.0;
        self.text(
            MARGIN,
            self.y + 8.0,
            11.0,
            &statement.subtitle,
            MUTED,
            false,
        );
        self.y += 26.0;
        let column = WIDTH / 2.0;
        for pair in statement.meta.chunks(2) {
            for (index, (key, value)) in pair.iter().enumerate() {
                let x = MARGIN + column * index as f32;
                self.text(x, self.y + 9.0, 9.0, key, MUTED, false);
                let shown = self.fonts.fit(value, 9.5, column - 70.0);
                self.text(x + 62.0, self.y + 9.0, 9.5, &shown, INK, false);
            }
            self.y += 17.0;
        }
        self.y += 6.0;
        self.line((MARGIN, self.y), (PAGE_W - MARGIN, self.y), LINE, 0.8);
        self.y += 18.0;
    }

    fn section(&mut self, section: &Section) {
        self.ensure(70.0);
        self.rect(MARGIN, self.y + 2.0, 3.0, 14.0, ACCENT);
        self.text(
            MARGIN + 10.0,
            self.y + 14.0,
            14.0,
            &section.title,
            INK,
            true,
        );
        self.y += 30.0;
        for block in &section.blocks {
            match block {
                Block::Metrics(metrics) => self.metrics(metrics),
                Block::Table(table) => self.table(table),
                Block::Chart(chart) => self.chart(chart),
                Block::Bars(bars) => self.bars(bars),
                Block::Heading(text) => {
                    self.ensure(48.0);
                    self.text(MARGIN, self.y + 10.0, 10.5, text, INK, true);
                    self.y += 20.0;
                }
                Block::Note(text) => self.note(text),
            }
        }
        self.y += 12.0;
    }

    fn metrics(&mut self, metrics: &[Metric]) {
        const HEIGHT: f32 = 56.0;
        const GAP: f32 = 8.0;
        for row in metrics.chunks(4) {
            self.ensure(HEIGHT + 8.0);
            let width = (WIDTH - GAP * 3.0) / 4.0;
            for (index, metric) in row.iter().enumerate() {
                let x = MARGIN + (width + GAP) * index as f32;
                self.rect(x, self.y, width, HEIGHT, CARD);
                self.text(x + 10.0, self.y + 16.0, 8.5, &metric.label, MUTED, false);
                let value = self.fonts.fit(&metric.value, 14.0, width - 16.0);
                let color = self.tone(metric.tone);
                self.text(x + 10.0, self.y + 35.0, 14.0, &value, color, true);
                if let Some(note) = &metric.note {
                    let note = self.fonts.fit(note, 7.5, width - 16.0);
                    self.text(x + 10.0, self.y + 49.0, 7.5, &note, MUTED, false);
                }
            }
            self.y += HEIGHT + 8.0;
        }
        self.y += 4.0;
    }

    fn note(&mut self, text: &str) {
        for line in self.fonts.wrap(text, 8.5, WIDTH) {
            self.ensure(14.0);
            self.text(MARGIN, self.y + 9.0, 8.5, &line, MUTED, false);
            self.y += 13.0;
        }
        self.y += 6.0;
    }

    fn bars(&mut self, bars: &[Bar]) {
        const ROW: f32 = 19.0;
        let label_w = 96.0;
        let value_w = 118.0;
        let track = WIDTH - label_w - value_w - 12.0;
        for bar in bars {
            self.ensure(ROW);
            let label = self.fonts.fit(&bar.label, 9.0, label_w - 6.0);
            self.text(MARGIN, self.y + 12.5, 9.0, &label, INK, false);
            let x = MARGIN + label_w;
            self.rect(x, self.y + 5.0, track, 8.0, CARD);
            let filled = (track * bar.fraction.clamp(0.0, 1.0)).max(if bar.fraction > 0.0 {
                1.5
            } else {
                0.0
            });
            if filled > 0.0 {
                self.rect(x, self.y + 5.0, filled, 8.0, ACCENT);
            }
            self.text_right(PAGE_W - MARGIN, self.y + 12.5, 9.0, &bar.value, INK, false);
            self.y += ROW;
        }
        self.y += 8.0;
    }

    fn table(&mut self, table: &Table) {
        const ROW: f32 = 18.0;
        const SIZE: f32 = 8.5;
        const PAD: f32 = 6.0;
        let total: f32 = table
            .columns
            .iter()
            .map(|c| c.weight)
            .sum::<f32>()
            .max(0.001);
        let widths: Vec<f32> = table
            .columns
            .iter()
            .map(|c| WIDTH * c.weight / total)
            .collect();
        let header = |this: &mut Self| {
            this.rect(MARGIN, this.y, WIDTH, ROW, CARD);
            let mut x = MARGIN;
            for (column, width) in table.columns.iter().zip(&widths) {
                let title = this.fonts.fit(&column.title, SIZE, width - PAD * 2.0);
                match column.align {
                    Align::Left => this.text(x + PAD, this.y + 12.5, SIZE, &title, MUTED, true),
                    Align::Right => {
                        this.text_right(x + width - PAD, this.y + 12.5, SIZE, &title, MUTED, true)
                    }
                }
                x += width;
            }
            this.y += ROW;
        };
        self.ensure(ROW * 3.0);
        header(self);
        let mut rows: Vec<(&Vec<Cell>, bool)> = table.rows.iter().map(|r| (r, false)).collect();
        if let Some(total) = &table.total {
            rows.push((total, true));
        }
        for (index, (row, is_total)) in rows.into_iter().enumerate() {
            if self.y + ROW > BOTTOM {
                self.page_break();
                header(self);
            }
            if is_total {
                self.line((MARGIN, self.y), (PAGE_W - MARGIN, self.y), INK, 0.6);
            } else if index % 2 == 1 {
                self.rect(MARGIN, self.y, WIDTH, ROW, ZEBRA);
            }
            let mut x = MARGIN;
            for ((cell, column), width) in row.iter().zip(&table.columns).zip(&widths) {
                let shown = self.fonts.fit(&cell.text, SIZE, width - PAD * 2.0);
                let color = self.tone(cell.tone);
                match column.align {
                    Align::Left => self.text(x + PAD, self.y + 12.5, SIZE, &shown, color, is_total),
                    Align::Right => self.text_right(
                        x + width - PAD,
                        self.y + 12.5,
                        SIZE,
                        &shown,
                        color,
                        is_total,
                    ),
                }
                x += width;
            }
            self.y += ROW;
        }
        self.line((MARGIN, self.y), (PAGE_W - MARGIN, self.y), LINE, 0.6);
        self.y += 12.0;
    }

    fn chart(&mut self, chart: &Chart) {
        const HEIGHT: f32 = 150.0;
        const LEFT: f32 = 62.0;
        self.ensure(HEIGHT + 30.0);
        let (Some(low), Some(high)) = (chart.ticks.first(), chart.ticks.last()) else {
            return;
        };
        let (low, high) = (low.0, high.0);
        let span = (high - low).max(f64::EPSILON);
        let top = self.y + 6.0;
        let plot_x = MARGIN + LEFT;
        let plot_w = WIDTH - LEFT;
        let y_of =
            |value: f64| top + HEIGHT * (1.0 - ((value - low) / span).clamp(0.0, 1.0) as f32);
        for (value, label) in &chart.ticks {
            let y = y_of(*value);
            self.line((plot_x, y), (PAGE_W - MARGIN, y), LINE, 0.5);
            self.text_right(plot_x - 6.0, y + 3.0, 7.5, label, MUTED, false);
        }
        let count = chart.values.len();
        if count >= 2 {
            let points: Vec<(f32, f32)> = chart
                .values
                .iter()
                .enumerate()
                .map(|(i, v)| (plot_x + plot_w * i as f32 / (count - 1) as f32, y_of(*v)))
                .collect();
            self.ops().push(Op::Poly {
                points,
                color: ACCENT,
                width: 1.4,
                fill_to: Some(top + HEIGHT),
            });
        }
        for (position, label) in &chart.x_labels {
            let width = self.fonts.width(label, 7.5);
            let x = (plot_x + plot_w * position - width / 2.0)
                .clamp(plot_x - 10.0, PAGE_W - MARGIN - width);
            self.text(x, top + HEIGHT + 14.0, 7.5, label, MUTED, false);
        }
        self.y = top + HEIGHT + 28.0;
    }
}
