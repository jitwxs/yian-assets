use valuation::treemap;

#[test]
fn treemap_tiles_fill_the_area_in_proportion_without_overlap() {
    let items: Vec<(String, f64)> = [
        ("a", 50.0),
        ("b", 30.0),
        ("c", 15.0),
        ("d", 5.0),
        ("neg", -3.0),
    ]
    .iter()
    .map(|(l, v)| ((*l).to_owned(), *v))
    .collect();
    let tiles = treemap(&items, 200.0, 100.0);
    assert_eq!(tiles.len(), 4, "non-positive values are dropped");
    let area: f64 = tiles.iter().map(|t| t.w * t.h).sum();
    assert!((area - 20_000.0).abs() < 1e-6);
    for tile in &tiles {
        assert!((tile.w * tile.h / 20_000.0 - tile.value / 100.0).abs() < 1e-9);
        assert!(
            tile.x >= -1e-9
                && tile.y >= -1e-9
                && tile.x + tile.w <= 200.0 + 1e-9
                && tile.y + tile.h <= 100.0 + 1e-9
        );
    }
    for (i, a) in tiles.iter().enumerate() {
        for b in &tiles[i + 1..] {
            let overlap_w = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
            let overlap_h = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
            assert!(
                overlap_w <= 1e-9 || overlap_h <= 1e-9,
                "{} overlaps {}",
                a.label,
                b.label
            );
        }
    }
    assert!(treemap(&[], 10.0, 10.0).is_empty());
}
