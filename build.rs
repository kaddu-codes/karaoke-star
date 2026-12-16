//! Build script: on Windows, the program's icon and version details go into
//! the .exe, for Explorer and the taskbar. Other systems take the icon from
//! the menu entry (`packaging/karaoke-star.desktop`).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=packaging/icons/karaoke-star.ico");
    windows_resources();
}

#[cfg(windows)]
fn windows_resources() {
    let mut resources = winresource::WindowsResource::new();
    resources.set_icon("packaging/icons/karaoke-star.ico");
    resources.set("ProductName", "Karaoke Star");
    resources.set("FileDescription", "Karaoke Star");
    // A build script reports failure by panicking: the build stops with
    // this message.
    if let Err(error) = resources.compile() {
        panic!("could not add the icon to the program: {error}");
    }
}

#[cfg(not(windows))]
fn windows_resources() {}
