use poster::{Poster, change_percent, max_drawdown};

fn poster(amounts: Option<(String, String)>) -> Poster {
    Poster {
        period: "2026-01-01 至 2026-12-05".to_owned(),
        series: vec![100.0, 120.0, 90.0, 130.0],
        gold_percent: Some(10.0),
        amounts,
        rise_color: "#e5484d".to_owned(),
        fall_color: "#30a46c".to_owned(),
    }
}

#[test]
fn change_and_drawdown_follow_the_series() {
    assert_eq!(change_percent(&[100.0, 130.0]), Some(30.0));
    assert_eq!(change_percent(&[0.0, 5.0]), None);
    assert_eq!(change_percent(&[5.0]), None);
    assert_eq!(max_drawdown(&[100.0, 120.0, 90.0, 130.0]), 25.0);
    assert_eq!(max_drawdown(&[1.0, 2.0, 3.0]), 0.0);
}

#[test]
fn amounts_appear_only_when_given() {
    rust_i18n::set_locale("zh-CN");
    let hidden = poster(None).svg();
    assert!(!hidden.contains("→"));
    assert!(hidden.contains("+30.00%"));
    assert!(hidden.contains("-25.00%"));
    assert!(hidden.contains("+20.00 个百分点"));
    let shown = poster(Some(("¥100".to_owned(), "¥130".to_owned()))).svg();
    assert!(shown.contains("¥100 → ¥130"));
}

#[test]
fn the_poster_renders_to_a_png_of_the_expected_size() {
    let bytes = poster(None).png().unwrap();
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    assert_eq!((width, height), (1080, 1350));
}
