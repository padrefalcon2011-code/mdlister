fn main() {
    // Встраиваем иконку (app.rc -> assets/icon.ico) в exe.
    println!("cargo:rerun-if-changed=assets/icon.ico");
    embed_resource::compile("app.rc", embed_resource::NONE)
        .manifest_optional()
        .unwrap();
}
