//! Bettet unter Windows Symbol, Versionsangaben und Manifest in die .exe ein.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/netpulse.manifest");
    #[cfg(windows)]
    {
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("assets/icon.ico")
            .set_manifest_file("assets/netpulse.manifest");
        resource
            .compile()
            .expect("Windows-Ressourcen ließen sich nicht einbetten");
    }
}
