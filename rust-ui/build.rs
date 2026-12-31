//! Puts the logo, the name and the release number into the Windows program, where Explorer reads them.

use std::path::Path;
use std::process::Command;

/// The number after `rust-v` in the tag of the release. GitHub counts on from the newest release by itself and gives the
/// number in `SLOP_FACTORY_NUMBER`. Change this one only for a larger step, such as to 5.0.
const RELEASE: &str = "5.0";

const RESOURCES: &str = r#"
1 ICON "ICON_PATH"
1 VERSIONINFO
FILEVERSION PLACES
PRODUCTVERSION PLACES
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "FileDescription", "Slop Factory"
      VALUE "FileVersion", "NUMBER"
      VALUE "ProductVersion", "NUMBER"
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
    let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets/prod/slop-black-windows.ico");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=SLOP_FACTORY_NUMBER");
    println!("cargo:rerun-if-env-changed=SLOP_FACTORY_CLI_BINARY");
    let release = std::env::var("SLOP_FACTORY_NUMBER").unwrap_or_else(|_| RELEASE.to_owned());
    println!("cargo:rustc-env=SLOP_FACTORY_RELEASE={release}");
    // One that a person built has no number of GitHub, and the newest release is another program than theirs.
    let published = std::env::var_os("SLOP_FACTORY_NUMBER").is_some();
    println!("cargo:rustc-env=SLOP_FACTORY_PUBLISHED={published}");
    println!("cargo:rerun-if-changed={}", icon.display());
    let target = std::env::var("TARGET").unwrap_or_default();
    let folder = std::env::var("OUT_DIR").expect("cargo names a folder");
    let bundled = Path::new(&folder).join("slop-cli.exe");
    if let Some(cli) = std::env::var_os("SLOP_FACTORY_CLI_BINARY") {
        println!("cargo:rerun-if-changed={}", Path::new(&cli).display());
        std::fs::copy(cli, bundled).expect("the CLI binary can be bundled");
    } else {
        std::fs::write(bundled, []).expect("the folder of the build can be written");
    }
    if !target.ends_with("windows-gnu") {
        return;
    }
    let (script, object) = (Path::new(&folder).join("app.rc"), Path::new(&folder).join("app.o"));
    let (whole, part) = release.split_once('.').unwrap_or((&release, "0"));
    let text = RESOURCES.replace("PLACES", &format!("{whole},{part},0,0")).replace("NUMBER", &release);
    let text = text.replace("ICON_PATH", &icon.display().to_string().replace('\\', "/"));
    std::fs::write(&script, text).expect("the folder of the build can be written");
    let tool = Command::new("x86_64-w64-mingw32-windres").arg(&script).args(["-O", "coff", "-o"]).arg(&object).status();
    // Without the tool the program works all the same, only with the plain picture of Windows.
    match tool {
        Ok(status) if status.success() => {
            println!("cargo:rustc-link-arg-bin=slop-factory={}", object.display());
        }
        problem => println!("cargo:warning=The program gets no icon: {problem:?}"),
    }
}
