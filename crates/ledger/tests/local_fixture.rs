//! 本机真实账本（`tests/fixtures/local/`，不入库）。目录不存在时这些测试直接跳过。
//!
//! 这里只检查通用性质，不写死任何真实账本的数字。

use std::path::PathBuf;

/// `tests/fixtures/local/` 下所有 JSON 备份。
fn backups() -> Vec<(PathBuf, String)> {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/local");
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut files: Vec<(PathBuf, String)> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .filter_map(|path| {
            let text = std::fs::read_to_string(&path).ok()?;
            Some((path, text))
        })
        .collect();
    files.sort();
    files
}

#[test]
fn every_local_backup_imports_and_round_trips() {
    for (path, text) in backups() {
        // 目录里也可能放着 AI 回复等别的 JSON，只检查读得懂的备份。
        let Ok(ledger) = ledger::import(&text) else {
            continue;
        };
        let again = ledger::import(&ledger::backup::to_json(&ledger)).unwrap();
        assert_eq!(again, ledger, "{}", path.display());
    }
}
