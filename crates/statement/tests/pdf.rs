use statement::{
    Bar, Block, Cell, Chart, Column, Fonts, Metric, Section, Statement, Table, Tone, page_count,
    pdf,
};

fn sample() -> Statement {
    let rows = (1..=70)
        .map(|i| {
            vec![
                Cell::from(format!("示例账户 {i}")),
                Cell::from(format!("¥{}.00", 1000 * i)),
                Cell::toned(format!("+{i}.5%"), Tone::Rise),
            ]
        })
        .collect();
    Statement {
        brand: "屹安资产".into(),
        title: "资产结单".into(),
        subtitle: "截至 2026-12-05".into(),
        meta: vec![
            ("计价货币".into(), "CNY".into()),
            ("记录期数".into(), "6".into()),
        ],
        footer: "生成于 2026-12-05".into(),
        rise: [0xc9, 0x3a, 0x2e],
        fall: [0x2e, 0x9b, 0x4f],
        sections: vec![
            Section {
                title: "摘要".into(),
                blocks: vec![
                    Block::Metrics(vec![
                        Metric::new("净资产", "¥889,929.21").note("较上期 +11.87%"),
                        Metric::new("总负债", "¥3,900.00").tone(Tone::Fall),
                    ]),
                    Block::Chart(Chart {
                        values: vec![1.0, 3.0, 2.0, 5.0],
                        ticks: vec![(0.0, "0".into()), (5.0, "5".into())],
                        x_labels: vec![(0.0, "2026-06".into()), (1.0, "2026-11".into())],
                    }),
                    Block::Bars(vec![Bar {
                        label: "现金".into(),
                        fraction: 0.6,
                        value: "¥1.00 · 60%".into(),
                    }]),
                    Block::Note("说明文字".repeat(80)),
                ],
            },
            Section {
                title: "账户".into(),
                blocks: vec![Block::Table(Table {
                    columns: vec![
                        Column::left("账户", 2.0),
                        Column::right("市值", 1.0),
                        Column::right("涨跌", 1.0),
                    ],
                    rows,
                    total: Some(vec!["合计".into(), "¥1.00".into(), "".into()]),
                })],
            },
        ],
    }
}

#[test]
fn a_long_table_flows_onto_further_pages() {
    let Ok(fonts) = Fonts::system() else {
        eprintln!("没有中文字体，跳过");
        return;
    };
    let bytes = pdf(&sample(), &fonts).unwrap();
    assert!(bytes.starts_with(b"%PDF"));
    assert!(page_count(&sample(), &fonts) >= 2, "70 行的表要翻页");
    if let Ok(path) = std::env::var("STATEMENT_SAMPLE") {
        std::fs::write(path, &bytes).unwrap();
    }
}

#[test]
fn text_is_fitted_and_wrapped_by_measured_width() {
    let Ok(fonts) = Fonts::system() else { return };
    let fitted = fonts.fit("一个非常非常非常长的账户名称", 9.0, 40.0);
    assert!(fitted.ends_with('…'));
    assert!(fonts.width(&fitted, 9.0) <= 40.0);
    let lines = fonts.wrap(&"字".repeat(100), 9.0, 100.0);
    assert!(lines.len() > 5);
    assert!(lines.iter().all(|l| fonts.width(l, 9.0) <= 100.5));
}
