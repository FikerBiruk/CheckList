fn main() {
    // The program icon (resource 1), used for the window, the tray and notifications.
    #[cfg(windows)]
    {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("assets/icon.ico");
        r.set("ProductName", "CheckList");
        r.set("FileDescription", "CheckList");
        r.compile().expect("couldn't add the CheckList icon to the program");
    }
}
