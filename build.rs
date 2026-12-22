fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/storium.ico");
        res.set("ProductName", "Storium");
        res.set("FileDescription", "Storium — Windows Disk Usage Analyzer");
        if let Err(e) = res.compile() {
            println!("cargo:warning=winresource compile skipped: {}", e);
        }
    }
}
