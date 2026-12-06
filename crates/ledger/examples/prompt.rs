//! 生成提示词：`cargo run -p ledger --example prompt -- 账本.json 日期 [原文.txt]`。
//! 给了原文文件就接在提示词后面，方便直接试。
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(ledger), Some(date)) = (args.first(), args.get(1)) else {
        eprintln!("用法：prompt <账本.json> <日期> [原文.txt]");
        std::process::exit(2);
    };
    let ledger =
        ledger::import(&std::fs::read_to_string(ledger).expect("读不到账本")).expect("账本无效");
    print!(
        "{}",
        ledger::ai::prompt(&ledger, date.parse().expect("日期要写成 2026-12-05"))
    );
    if let Some(text) = args.get(2) {
        print!("{}", std::fs::read_to_string(text).expect("读不到原文"));
    }
}
