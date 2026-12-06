//! 界面文字的翻译文件检查：每个键三种语言齐全，英文里没有中文，
//! 占位符一致，源码里写死的键都有翻译。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

const LOCALES: [&str; 3] = ["en", "zh-CN", "zh-TW"];

#[derive(Deserialize)]
#[serde(untagged)]
enum Entry {
    Version(u32),
    Text(BTreeMap<String, String>),
}

/// 每个 crate 的 `locales/*.yml`，键 → 语言 → 文字。
fn crate_translations() -> BTreeMap<String, BTreeMap<String, BTreeMap<String, String>>> {
    let mut crates = BTreeMap::new();
    for dir in fs::read_dir("crates").unwrap() {
        let dir = dir.unwrap().path();
        let locales = dir.join("locales");
        if !locales.is_dir() {
            continue;
        }
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        let keys: &mut BTreeMap<_, _> = crates.entry(name).or_default();
        for file in fs::read_dir(&locales).unwrap() {
            let file = file.unwrap().path();
            let text = fs::read_to_string(&file).unwrap();
            let parsed: BTreeMap<String, Entry> = serde_saphyr::from_str(&text)
                .unwrap_or_else(|error| panic!("{}: {error}", file.display()));
            for (key, entry) in parsed {
                match entry {
                    Entry::Version(version) => assert_eq!(version, 2, "{}", file.display()),
                    Entry::Text(texts) => {
                        assert!(
                            keys.insert(key.clone(), texts).is_none(),
                            "{key} is defined twice in {}",
                            dir.display()
                        );
                    }
                }
            }
        }
    }
    crates
}

fn has_cjk(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c, '\u{3000}'..='\u{303f}' | '\u{4e00}'..='\u{9fff}' | '\u{ff00}'..='\u{ffef}'))
}

fn placeholders(text: &str) -> BTreeSet<&str> {
    text.match_indices("%{")
        .filter_map(|(start, _)| {
            let rest = &text[start + 2..];
            rest.find('}').map(|end| &rest[..end])
        })
        .collect()
}

#[test]
fn every_key_has_all_three_languages_with_the_same_placeholders() {
    let mut problems = Vec::new();
    for (krate, keys) in crate_translations() {
        for (key, texts) in keys {
            let found: BTreeSet<&str> = texts.keys().map(String::as_str).collect();
            if found != BTreeSet::from(LOCALES) {
                problems.push(format!("{krate}: {key} has {found:?}"));
                continue;
            }
            let english = &texts["en"];
            if has_cjk(english) {
                problems.push(format!("{krate}: {key} has Chinese in English: {english}"));
            }
            for (locale, text) in &texts {
                // AI 提示词里的 `{ ... }` 是 JSON 示意，不是省略号。
                if text.replace("{ ... }", "").contains("...") {
                    problems.push(format!("{krate}: {key} ({locale}) uses ... instead of …"));
                }
                if text.trim().is_empty() {
                    problems.push(format!("{krate}: {key} ({locale}) is empty"));
                }
                if placeholders(text) != placeholders(english) {
                    problems.push(format!("{krate}: {key} ({locale}) placeholders differ"));
                }
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// `t!("key"` 里写死的键。
fn literal_keys(source: &str) -> Vec<&str> {
    source
        .match_indices("t!(")
        .filter(|(start, _)| {
            // 跳过 `format!(` 之类的宏。
            !source[..*start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_')
        })
        .filter_map(|(start, _)| {
            let rest = source[start + 3..].trim_start().strip_prefix('"')?;
            rest.find('"').map(|end| &rest[..end])
        })
        .collect()
}

#[test]
fn every_key_used_in_the_source_is_translated() {
    let crates = crate_translations();
    let mut missing = Vec::new();
    for (krate, keys) in &crates {
        let mut files = Vec::new();
        rust_files(&Path::new("crates").join(krate).join("src"), &mut files);
        for file in files {
            let source = fs::read_to_string(&file).unwrap();
            for key in literal_keys(&source) {
                if !keys.contains_key(key) {
                    missing.push(format!("{}: {key}", file.display()));
                }
            }
        }
    }
    assert!(
        missing.is_empty(),
        "untranslated keys:\n{}",
        missing.join("\n")
    );
}
