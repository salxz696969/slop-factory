//! Puts the logo, the name and the number of the release (`rust-v4`) into the Windows program, where Explorer reads them.

use std::path::Path;
use std::process::Command;

const RESOURCES: &str = r#"
1 ICON "ICON_PATH"
1 VERSIONINFO
FILEVERSION 4,0,0,0
PRODUCTVERSION 4,0,0,0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "FileDescription", "Slop Factory"
      VALUE "FileVersion", "4"
      VALUE "ProductVersion", "4"
      VALUE "ProductName", "Slop Factory"
      VALUE "OriginalFilename", "slop-factory.exe"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#;

fn main() {
    let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets/prod/t3-black-windows.ico");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", icon.display());
    let target = std::env::var("TARGET").unwrap_or_default();
    if !target.ends_with("windows-gnu") {
        return;
    }
    let folder = std::env::var("OUT_DIR").expect("cargo names a folder");
    let (script, object) = (Path::new(&folder).join("app.rc"), Path::new(&folder).join("app.o"));
    let text = RESOURCES.replace("ICON_PATH", &icon.display().to_string().replace('\\', "/"));
    std::fs::write(&script, text).expect("the folder of the build can be written");
    let tool = Command::new("x86_64-w64-mingw32-windres").arg(&script).args(["-O", "coff", "-o"]).arg(&object).status();
    // Without the tool the program works all the same, only with the plain picture of Windows.
    match tool {
        Ok(status) if status.success() => println!("cargo:rustc-link-arg-bins={}", object.display()),
        problem => println!("cargo:warning=The program gets no icon: {problem:?}"),
    }
}
