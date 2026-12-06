fn main() {
    // 翻译文件在编译期读入，改了要重新编译。
    println!("cargo:rerun-if-changed=locales");
}
