fn main() {
    // 翻译文件在编译期读入，改了要重新编译。
    println!("cargo:rerun-if-changed=locales");
    println!("cargo:rerun-if-changed=assets/item-icons");

    let icons = std::path::Path::new("assets/item-icons");
    let mut files: Vec<_> = std::fs::read_dir(icons)
        .expect("read item icons")
        .map(|entry| entry.expect("read icon entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "png"))
        .collect();
    files.sort();
    let mut output = String::from("&[\n");
    for file in files {
        let name = file
            .file_name()
            .expect("icon filename")
            .to_str()
            .expect("UTF-8 icon filename");
        let absolute = std::fs::canonicalize(&file).expect("resolve icon path");
        output.push_str(&format!(
            "({:?}, include_bytes!({:?}) as &[u8]),\n",
            format!("item-icons/{name}"),
            absolute.to_str().expect("UTF-8 icon path")
        ));
    }
    output.push_str("]\n");
    std::fs::write(
        std::path::Path::new(&std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("item_icons.rs"),
        output,
    )
    .expect("write item icon index");
}
