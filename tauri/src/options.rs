//! The command line, with the same names and the same refusals as the Electron version.

use std::path::{Component, Path, PathBuf};

const DEFAULT_FOLDER: &str = ".slop-factory-tauri";
/// Away from the everyday copy (13773), Dev (13873) and the Electron version (13973).
const DEFAULT_PORT: u16 = 14173;

#[derive(Debug, PartialEq)]
pub struct Options {
    pub data_dir: PathBuf,
    pub port: u16,
    /// The app takes this port and the browser panel the next one.
    pub debug_port: Option<u16>,
    pub overlay: Overlay,
}

/// What happens to the web page while a menu or dialog of the app covers a part of it.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Overlay {
    /// A still picture takes the place of the page.
    Picture,
    /// The page stays and gets a hole where the menu is.
    Holes,
}

pub const USAGE: &str = "\
  --data-dir <folder>       Where everything is kept. Default: .slop-factory-tauri in your home folder
  --port <number>           The port of the server. Default: 14173
  --debug-port <number>     Remote debugging on 127.0.0.1: the app on this port, the browser panel on the next. Off by default
  --overlay <picture|holes> What a menu over a web page does with the page. Default: holes";

pub fn parse(arguments: impl IntoIterator<Item = String>, home: &Path) -> Result<Options, String> {
    let mut data_dir = home.join(DEFAULT_FOLDER);
    let mut port = DEFAULT_PORT;
    let mut debug_port = None;
    let mut overlay = Overlay::Holes;
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        let (name, value) = match argument.split_once('=') {
            Some((name, value)) => (name.to_owned(), Some(value.to_owned())),
            None => (argument, arguments.next()),
        };
        let value = value.filter(|value| !value.is_empty());
        let value = value.ok_or_else(|| format!("{name} needs a value.\n\n{USAGE}"))?;
        match name.as_str() {
            "--data-dir" => data_dir = PathBuf::from(value),
            "--port" => port = number(&value)?,
            // The panel needs a port after this one.
            "--debug-port" => match number(&value)? {
                u16::MAX => return Err("--debug-port can be 65534 at most.".into()),
                port => debug_port = Some(port),
            },
            "--overlay" if value == "picture" => overlay = Overlay::Picture,
            "--overlay" if value == "holes" => overlay = Overlay::Holes,
            _ => return Err(format!("{name} {value} is not an option.\n\n{USAGE}")),
        }
    }
    if let Some(debug) = debug_port
        && (debug == port || debug + 1 == port)
    {
        return Err("--debug-port and --port are too close to each other.".into());
    }
    let absolute = std::path::absolute(&data_dir).map_err(|error| error.to_string())?;
    let data_dir = real(&absolute);
    if [&absolute, &data_dir].iter().any(|path| is_everyday(path)) {
        return Err(format!(
            "{} belongs to the everyday Slop Factory. Choose another folder with --data-dir.",
            absolute.display()
        ));
    }
    Ok(Options {
        data_dir,
        port,
        debug_port,
        overlay,
    })
}

fn number(value: &str) -> Result<u16, String> {
    match value.parse() {
        Ok(port) if port > 0 => Ok(port),
        _ => Err(format!("{value} is not a port. Use 1 to 65535.")),
    }
}

/// Windows ignores case, and dots or spaces at the end of a name.
fn is_everyday(path: &Path) -> bool {
    path.components().any(|part| match part {
        Component::Normal(name) => name
            .to_string_lossy()
            .trim_end_matches(['.', ' '])
            .eq_ignore_ascii_case(".t3"),
        _ => false,
    })
}

/// The folder behind links, also when its last parts do not exist yet.
fn real(path: &Path) -> PathBuf {
    if let Ok(found) = path.canonicalize() {
        // Other programs do not take the `\\?\` that Windows puts in front.
        let text = found.to_string_lossy();
        return match text.strip_prefix(r"\\?\") {
            Some(plain) if !plain.starts_with("UNC\\") => PathBuf::from(plain),
            _ => found,
        };
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => real(parent).join(name),
        _ => path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(arguments: &[&str]) -> Result<Options, String> {
        let home = std::env::temp_dir().join("slop-home");
        parse(arguments.iter().map(|text| (*text).to_owned()), &home)
    }

    #[test]
    fn defaults_and_both_ways_to_write_a_value() {
        let options = parsed(&[]).unwrap();
        assert!(options.data_dir.ends_with("slop-home/.slop-factory-tauri"));
        assert_eq!((options.port, options.debug_port), (14173, None));
        assert_eq!(options.overlay, Overlay::Holes);
        let options = parsed(&["--port=1", "--debug-port", "9222", "--overlay=picture"]).unwrap();
        assert_eq!((options.port, options.debug_port), (1, Some(9222)));
        assert_eq!(options.overlay, Overlay::Picture);
    }

    #[test]
    fn refuses_the_everyday_folder_and_wrong_values() {
        for arguments in [
            &["--data-dir", "/home/me/.t3"][..],
            &["--data-dir=/home/me/.T3/dev"],
            &["--data-dir=/home/me/.t3./dev"],
            &["--data-dir", ""],
            &["--data-dir"],
            &["--port=0"],
            &["--port=70000"],
            &["--debug-port=14173"],
            &["--debug-port=14172"],
            &["--verbose=1"],
        ] {
            assert!(parsed(arguments).is_err(), "{arguments:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_link_to_the_everyday_folder() {
        let folder = std::env::temp_dir().join(format!("slop-link-{}", std::process::id()));
        std::fs::create_dir_all(folder.join(".t3")).unwrap();
        std::os::unix::fs::symlink(folder.join(".t3"), folder.join("link")).unwrap();
        let link = folder.join("link/new").display().to_string();
        let answer = parsed(&["--data-dir", &link]);
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(answer.is_err());
    }
}
