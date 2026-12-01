//! Embed Windows resources: icon (generated from the brand orb), application
//! manifest (Per-Monitor-V2 DPI, asInvoker) and VERSIONINFO from Cargo.

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=res/novabar.manifest");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-env=NOVABAR_TARGET={}", std::env::var("TARGET").unwrap_or_default());
    println!("cargo:rerun-if-env-changed=NOVABAR_UPDATE_FEED");
    println!("cargo:rerun-if-env-changed=NOVABAR_UPDATE_PUBKEY");
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let parts: Vec<u16> = version
        .split(['.', '-', '+'])
        .take(3)
        .map(|p| p.parse().unwrap_or(0))
        .collect();
    let (major, minor, patch) = (parts[0], parts.get(1).copied().unwrap_or(0), parts.get(2).copied().unwrap_or(0));
    let v4 = format!("{major}.{minor}.{patch}.0");

    std::fs::write(out.join("novabar.ico"), novabar_brand::ico(&novabar_brand::ICO_SIZES)).unwrap();
    let manifest = std::fs::read_to_string("res/novabar.manifest").unwrap().replace("@VERSION4@", &v4);
    std::fs::write(out.join("novabar.manifest"), manifest).unwrap();

    let rc = format!(
        r#"#include <winver.h>
1 ICON "novabar.ico"
1 24 "novabar.manifest"
VS_VERSION_INFO VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEOS VOS_NT_WINDOWS32
FILETYPE VFT_APP
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "NovaBar contributors\0"
      VALUE "FileDescription", "NovaBar desktop dock\0"
      VALUE "FileVersion", "{version}\0"
      VALUE "InternalName", "novabar\0"
      VALUE "LegalCopyright", "MIT OR Apache-2.0\0"
      VALUE "OriginalFilename", "novabar.exe\0"
      VALUE "ProductName", "NovaBar\0"
      VALUE "ProductVersion", "{version}\0"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let rc_path = out.join("novabar.rc");
    std::fs::write(&rc_path, rc).unwrap();
    embed_resource::compile(&rc_path, embed_resource::NONE).manifest_required().unwrap();
}
