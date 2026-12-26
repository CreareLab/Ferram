fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=assets/ferram.ico");

    #[cfg(target_os = "windows")]
    {
        println!("cargo:rustc-link-arg=/DEPENDENTLOADFLAG:0x800");

        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/ferram.ico");
        res.set_manifest_file("app.manifest");
        res.set("ProductName", "Ferram");
        res.set("FileDescription", "Ferram");
        res.set("OriginalFilename", "ferram.exe");
        res.set("LegalCopyright", "Ferram");
        res.compile().expect("Failed to compile Windows icon & version resources");
    }
}
