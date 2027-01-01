use serde_json::{Value, json};
use slop_factory::cli_wire::{self, Action, Input};
use slop_factory::voices;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const HELP: &str = "\
Usage: slop [--state-dir <folder>] [--window <id>] <command>
  app [path]              Open a folder as a project tab (default: current directory)
  state                   Read the current project, thread, and open tabs
  windows                 List open desktop windows and their IDs
  window <command>        Focus, minimize, maximize, restore, or close a window
  commands                List desktop commands and their availability
  run <command-id>        Run a command from the desktop command menu
  thread <id>             Open a thread
  split <id> <side>       Open a thread or project at the left, right, above or below of the one with the
                          keyboard, or here in its place
  moved <old> <new|back>  Say where a moved folder is now, so its chats go along, or take that back
  panel <id>              Give the side panel to one of the threads on the screen
  file <path>              Open a file
  page <url> [thread-id]   Open an in-app browser tab
  browser <command> <tab-id> [json]
                          Use status, snapshot, screen, navigate, or act
  update                  Install the desktop update when threads finish
  update status           Check the running version and update progress
  methods                 List server methods available in the app session
  rpc [--first] <method> [json]
                          Call a server method using the app's session
                          Use rpc slop.barColors to check saved project header colors
                          Use --first for the first batch of a subscription
                          Pass - as JSON to read the payload from standard input
  screen <png-path>        Capture the app window and print its scale
  desktop status|stop      See which thread controls the laptop's screen, or take it back
  voice [off|matters|live|calm|conversational|<name>]
                          See or choose what the app says aloud while agents work
  outside <on|off>        List the chats of agents that this app did not start
  look [<part> <value>]    See how the app looks and what there is to choose, or change one part
  agents                   List the agents, and which of them are here and signed in
  agents install <id>      Install one with the command of its maker
  mcp                      List the MCPs that all agents get
  mcp add <name> <command> [args...]
  mcp add <name> <address> Add one that is a program, or one at an address
  mcp <on|off|check|remove> <name>
                          Turn one on or off, ask it for its tools, or remove it
  repos [folder]           List the Git repositories in a folder, and how much changed in each
  edits <thread-id>        Show what the agent of a chat edited, with or without Git
  export <thread-id> [file]
                          Write a chat as Markdown, or print it
  backup <file>            Keep all chats and settings in one new file, without passwords
  restore <file>           Bring a backup back at the next start of the app
  input <json>             Send click, move, button, scroll, key, or text to the app
  --version               Print the release number";

fn absolute(path: &Path) -> Result<String, String> {
    let path = std::path::absolute(path).map_err(|error| error.to_string())?;
    path.into_os_string().into_string().map_err(|_| "The path is not valid Unicode.".into())
}

fn parse<T: serde::de::DeserializeOwned>(input: &str) -> Result<T, String> {
    if input == "-" { serde_json::from_reader(std::io::stdin().lock()) } else { serde_json::from_str(input) }
        .map_err(|error| error.to_string())
}

fn rpc(method: &str, payload: Value) -> Action {
    Action::Rpc { method: method.into(), payload, first: false }
}

fn action(args: &[String]) -> Result<Action, String> {
    let action = match args {
        [command] if command == "app" => Action::OpenProject { path: absolute(Path::new("."))? },
        [command, path] if command == "app" => Action::OpenProject { path: absolute(Path::new(path))? },
        [command] if command == "state" => Action::State,
        [command] if command == "repos" => rpc("review.getRepositories", json!({ "cwd": absolute(Path::new("."))? })),
        [command, path] if command == "repos" => {
            rpc("review.getRepositories", json!({ "cwd": absolute(Path::new(path))? }))
        }
        [command, id] if command == "edits" => rpc("review.getThreadEdits", json!({ "threadId": id })),
        [command, rest @ ..] if command == "update" && (rest.is_empty() || rest == ["status"]) => {
            Action::Rpc { method: "slop.update".into(), payload: json!({ "start": rest.is_empty() }), first: false }
        }
        [command] if command == "windows" => Action::Windows,
        [window, command] if window == "window" => Action::Window { command: command.clone() },
        [command] if command == "commands" => Action::Commands,
        [run, command] if run == "run" => Action::Run { command: command.clone() },
        [command, id, side] if command == "split" => Action::SplitThread { id: id.clone(), side: side.clone() },
        [command, from, to] if command == "moved" => {
            let folder = |path: &String| absolute(Path::new(path));
            let to = if to == "back" { String::new() } else { folder(to)? };
            Action::Rpc {
                method: "folders.move".into(),
                payload: json!({ "from": folder(from)?, "to": to }),
                first: false,
            }
        }
        [command, id] if command == "panel" => Action::PanelThread { id: id.clone() },
        [command, id] if command == "thread" => Action::OpenThread { id: id.clone() },
        [command, path] if command == "file" => Action::OpenFile { path: absolute(Path::new(path))? },
        [command, url] if command == "page" => Action::OpenPage { url: url.clone() },
        [command, url, thread] if command == "page" => Action::Rpc {
            method: "slop.browser".into(),
            payload: json!({ "command": "open", "threadId": thread, "arguments": { "url": url } }),
            first: false,
        },
        [browser, command, id, rest @ ..] if browser == "browser" && rest.len() <= 1 => {
            let arguments = rest.first().map(|input| parse(input)).transpose()?.unwrap_or_else(|| json!({}));
            Action::Rpc {
                method: "slop.browser".into(),
                payload: json!({ "command": command, "tabId": id, "arguments": arguments }),
                first: false,
            }
        }
        [command, _] if command == "screen" => Action::Screen,
        [command, which] if command == "desktop" && (which == "status" || which == "stop") => {
            Action::Rpc { method: "slop.screen".into(), payload: json!({ "command": which }), first: false }
        }
        [command] if command == "voice" => {
            Action::Rpc { method: "slop.liveTalk".into(), payload: json!({}), first: false }
        }
        [command, mode] if command == "voice" && ["off", "matters", "live"].contains(&&**mode) => {
            let patch = json!({ "patch": { "liveTalk": mode } });
            Action::Rpc { method: "server.updateSettings".into(), payload: patch, first: false }
        }
        [command, tone] if command == "voice" && voices::TONES.contains(&&**tone) => {
            let patch = json!({ "patch": { "liveTalkTone": tone } });
            Action::Rpc { method: "server.updateSettings".into(), payload: patch, first: false }
        }
        [command, voice]
            if command == "voice"
                && (voice == "mac" || voice.starts_with(voices::SYSTEM) || voices::VOICES.contains(&&**voice)) =>
        {
            let patch = json!({ "patch": { "liveTalkVoice": if voice == "mac" { "" } else { voice } } });
            Action::Rpc { method: "server.updateSettings".into(), payload: patch, first: false }
        }
        [command, on] if command == "outside" && (on == "on" || on == "off") => {
            let patch = json!({ "patch": { "outsideChats": on == "on" } });
            Action::Rpc { method: "server.updateSettings".into(), payload: patch, first: false }
        }
        [command] if command == "agents" => Action::Agents { install: None },
        [command, install, agent] if command == "agents" && install == "install" => {
            Action::Agents { install: Some(agent.clone()) }
        }
        [command] if command == "mcp" => rpc("mcp.list", json!({})),
        [command, add, name, url] if command == "mcp" && add == "add" && url.contains("://") => {
            rpc("mcp.save", json!({ "name": name, "url": url }))
        }
        [command, add, name, program, args @ ..] if command == "mcp" && add == "add" => {
            rpc("mcp.save", json!({ "name": name, "command": program, "args": args }))
        }
        [command, on, name] if command == "mcp" && (on == "on" || on == "off") => {
            rpc("mcp.turn", json!({ "name": name, "on": on == "on" }))
        }
        [command, what, name] if command == "mcp" && (what == "remove" || what == "check") => {
            rpc(if what == "remove" { "mcp.remove" } else { "mcp.check" }, json!({ "name": name }))
        }
        [command, thread, ..] if command == "export" && args.len() <= 3 => {
            rpc("thread.export", json!({ "threadId": thread }))
        }
        [command, file] if command == "backup" => rpc("backup.save", json!({ "to": absolute(Path::new(file))? })),
        [command, file] if command == "restore" => rpc("backup.restore", json!({ "from": absolute(Path::new(file))? })),
        [command] if command == "look" => Action::Look { part: None, value: None },
        [command, part, value] if command == "look" => {
            Action::Look { part: Some(part.clone()), value: Some(value.clone()) }
        }
        [command, input] if command == "input" => Action::Input { input: parse::<Input>(input)? },
        [command] if command == "methods" => {
            Action::Rpc { method: "slop.methods".into(), payload: json!({}), first: false }
        }
        [command, rest @ ..] if command == "rpc" => {
            let (first, rest) = match rest {
                [flag, rest @ ..] if flag == "--first" => (true, rest),
                rest => (false, rest),
            };
            let (method, payload) = match rest {
                [method] => (method, json!({})),
                [method, payload] => (method, parse(payload)?),
                _ => return Err(HELP.into()),
            };
            Action::Rpc { method: method.clone(), payload, first }
        }
        _ => return Err(HELP.into()),
    };
    Ok(action)
}

/// Writes the text of a chat where it is wanted, or on the screen.
fn save_chat(answer: &Value, file: Option<&String>) -> Result<(), String> {
    let text = answer["text"].as_str().ok_or("The app returned no chat.")?;
    let Some(file) = file else {
        print!("{text}");
        return Ok(());
    };
    let mut fresh = std::fs::File::create_new(file).map_err(|error| format!("{file}: {error}"))?;
    std::io::Write::write_all(&mut fresh, text.as_bytes()).map_err(|error| error.to_string())
}

fn save_screen(answer: &mut Value, path: &str) -> Result<(), String> {
    let encoded = answer.as_object_mut().and_then(|answer| answer.remove("png"));
    let hex = encoded.as_ref().and_then(Value::as_str).ok_or("The app returned no screenshot.")?;
    let (pairs, rest) = hex.as_bytes().as_chunks::<2>();
    if !rest.is_empty() {
        return Err("The app returned an invalid screenshot.".into());
    }
    let bytes: Result<Vec<_>, _> =
        pairs.iter().map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap_or_default(), 16)).collect();
    let bytes = bytes.map_err(|error| error.to_string())?;
    let file = absolute(Path::new(path))?;
    std::fs::write(&file, bytes).map_err(|error| error.to_string())?;
    answer["path"] = json!(file);
    Ok(())
}

fn run(mut args: &[String]) -> Result<(), String> {
    let mut folder = std::env::var_os("SLOP_FACTORY_CLI_STATE_DIR").map(PathBuf::from).or_else(cli_wire::state_dir);
    let mut window = 0;
    while let [flag, value, rest @ ..] = args {
        match flag.as_str() {
            "--state-dir" => folder = Some(PathBuf::from(value)),
            "--window" => window = value.parse().map_err(|_| "The window ID should be a number.")?,
            _ => break,
        }
        args = rest;
    }
    match args {
        [] => println!("{HELP}"),
        [help] if help == "--help" || help == "-h" => println!("{HELP}"),
        [version] if version == "--version" || version == "-V" => {
            println!("slop {}", env!("SLOP_FACTORY_RELEASE"));
        }
        args => {
            let folder = folder.ok_or("No home directory. Pass --state-dir.")?;
            let mut answer = cli_wire::connect(&folder, window, action(args)?)?;
            if let [command, _, rest @ ..] = args
                && command == "export"
            {
                return save_chat(&answer, rest.first());
            }
            if let [command, path] = args
                && command == "screen"
            {
                save_screen(&mut answer, path)?;
            }
            println!("{}", serde_json::to_string_pretty(&answer).map_err(|error| error.to_string())?);
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run(&std::env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
