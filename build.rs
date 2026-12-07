fn main() {
    println!("cargo:rerun-if-changed=assets/telegram-web-fix.ico");
    winresource::WindowsResource::new()
        .set_icon("assets/telegram-web-fix.ico")
        .set("FileDescription", "Telegram Web Fix")
        .set("ProductName", "Telegram Web Fix")
        .compile()
        .expect("Windows SDK resource compiler is required");
}
