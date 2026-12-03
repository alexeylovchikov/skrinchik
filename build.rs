//! Windows only: gives the program a manifest that makes UTF-8 its code page.
//!
//! The recognition engine opens its model files with the C library's narrow-character
//! functions. Without this setting those take a path in the system's legacy code page, so the
//! models could not be opened from a user folder with a name outside that code page, such as
//! a Cyrillic one on a system set up for English. The setting works from Windows 10 version
//! 1903 on. Everything else the program had without a manifest is left as it was.

use embed_manifest::manifest::{ActiveCodePage, DpiAwareness};
use embed_manifest::{embed_manifest, new_manifest};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let manifest = new_manifest("Skrinchik")
            .active_code_page(ActiveCodePage::Utf8)
            // the window library sets the scaling mode itself when the program starts
            .dpi_awareness(DpiAwareness::UnawareByDefault)
            .remove_dependency("Microsoft.Windows.Common-Controls");
        embed_manifest(manifest).expect("could not embed the Windows manifest");
    }
}
