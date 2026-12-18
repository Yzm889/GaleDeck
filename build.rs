use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=assets/galedeck.res");
    println!("cargo:rerun-if-changed=assets/galedeck.ico");
    println!("cargo:rerun-if-changed=assets/galedeck.rc");

    // The checked-in resource is compiled from galedeck.rc with the Windows
    // SDK rc.exe. Passing it to MSVC's linker embeds RT_GROUP_ICON in both
    // executables without adding a build-time crate or requiring rc.exe on
    // every developer machine. See assets/render_icon.py for the artwork.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        let resource = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap())
            .join("assets")
            .join("galedeck.res");
        println!("cargo:rustc-link-arg-bins={}", resource.display());
    }
}
