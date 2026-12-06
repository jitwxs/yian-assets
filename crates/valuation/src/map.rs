//! 资产版图（treemap）的布局。纯几何，不碰界面。

#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub label: String,
    pub value: f64,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// 方块树图（squarified）。`items` 无需排序；非正数的忽略。结果铺满 `w × h`。
pub fn treemap(items: &[(String, f64)], w: f64, h: f64) -> Vec<Tile> {
    let mut items: Vec<(String, f64)> = items.iter().filter(|(_, v)| *v > 0.0).cloned().collect();
    items.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let total: f64 = items.iter().map(|item| item.1).sum();
    let mut tiles = Vec::new();
    if total <= 0.0 || w <= 0.0 || h <= 0.0 {
        return tiles;
    }
    let scale = w * h / total;
    let areas: Vec<(String, f64, f64)> =
        items.into_iter().map(|(l, v)| (l, v, v * scale)).collect();
    let (mut x, mut y, mut rw, mut rh) = (0.0, 0.0, w, h);
    let mut index = 0;
    while index < areas.len() {
        let side = rw.min(rh);
        // 往当前这一行里放，直到最差长宽比不再变好。
        let worst = |row: &[(String, f64, f64)]| {
            let sum: f64 = row.iter().map(|r| r.2).sum();
            row.iter()
                .map(|r| {
                    let ratio = (side * side * r.2) / (sum * sum);
                    ratio.max(1.0 / ratio)
                })
                .fold(0.0, f64::max)
        };
        let mut end = index + 1;
        while end < areas.len() && worst(&areas[index..=end]) <= worst(&areas[index..end]) {
            end += 1;
        }
        let row = &areas[index..end];
        let sum: f64 = row.iter().map(|r| r.2).sum();
        if rw >= rh {
            let col = sum / rh;
            let mut cy = y;
            for (label, value, area) in row {
                let th = area / col;
                tiles.push(Tile {
                    label: label.clone(),
                    value: *value,
                    x,
                    y: cy,
                    w: col,
                    h: th,
                });
                cy += th;
            }
            x += col;
            rw -= col;
        } else {
            let band = sum / rw;
            let mut cx = x;
            for (label, value, area) in row {
                let tw = area / band;
                tiles.push(Tile {
                    label: label.clone(),
                    value: *value,
                    x: cx,
                    y,
                    w: tw,
                    h: band,
                });
                cx += tw;
            }
            y += band;
            rh -= band;
        }
        index = end;
    }
    tiles
}
