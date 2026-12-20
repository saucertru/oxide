fn main() {
    println!("cargo:rerun-if-changed=assets/rustcordia.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        res.set_windres_path("x86_64-w64-mingw32-windres");
        res.set_ar_path("x86_64-w64-mingw32-ar");
    }
    res.set_icon("assets/rustcordia.ico")
        .set("ProductName", "Rustcordia")
        .set("FileDescription", "Rustcordia")
        .set("CompanyName", "saucertru");
    res.compile().expect("embedding the icon");
}
