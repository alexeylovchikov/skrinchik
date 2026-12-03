//! Windows only: gives the program its manifest, its icon and its version details.
//!
//! The manifest makes UTF-8 the program's code page. The recognition engine opens its model
//! files with the C library's narrow-character functions. Without this setting those take a
//! path in the system's legacy code page, so the models could not be opened from a user folder
//! with a name outside that code page, such as a Cyrillic one on a system set up for English.
//! The setting works from Windows 10 version 1903 on. Everything else the program had without
//! a manifest is left as it was.
//!
//! The icon (`packaging/windows/skrinchik.ico`, made from `assets/icon/skrinchik.svg` by
//! `packaging/windows/make-icon.sh`) is what Explorer, the taskbar and the Start menu show for
//! `skrinchik.exe`. The version details are what the file's Properties window shows, and what
//! the installer compares when a newer version replaces an older one.

use embed_manifest::manifest::{ActiveCodePage, DpiAwareness};
use embed_manifest::{embed_manifest, new_manifest};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=packaging/windows/skrinchik.ico");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let manifest = new_manifest("Skrinchik")
            .active_code_page(ActiveCodePage::Utf8)
            // the window library sets the scaling mode itself when the program starts
            .dpi_awareness(DpiAwareness::UnawareByDefault)
            .remove_dependency("Microsoft.Windows.Common-Controls");
        embed_manifest(manifest).expect("could not embed the Windows manifest");
        embed_icon_and_version();
    }
}

/// Writes a resource script with the icon and the version from `Cargo.toml` and compiles it
/// into the program (with `rc.exe` of the Windows SDK, or `windres` for a MinGW target).
fn embed_icon_and_version() {
    let env = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    // The resource compilers read a backslash in a quoted path as an escape; both take `/`.
    let icon = format!("{}/packaging/windows/skrinchik.ico", env("CARGO_MANIFEST_DIR")).replace('\\', "/");
    let version = env("CARGO_PKG_VERSION");
    let numbers = format!("{},{},{},0", env("CARGO_PKG_VERSION_MAJOR"), env("CARGO_PKG_VERSION_MINOR"), env("CARGO_PKG_VERSION_PATCH"));
    let script = format!(
        r#"1 ICON "{icon}"

1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Skrinchik"
      VALUE "FileDescription", "Skrinchik"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "skrinchik"
      VALUE "LegalCopyright", "GPL-3.0-or-later"
      VALUE "OriginalFilename", "skrinchik.exe"
      VALUE "ProductName", "Skrinchik"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let path = std::path::Path::new(&env("OUT_DIR")).join("skrinchik.rc");
    std::fs::write(&path, script).expect("could not write the resource script");
    embed_resource::compile(&path, embed_resource::NONE).manifest_required().expect("could not compile the icon and the version details into the program");
}
