//! Which command runs in a terminal, for its label and to know that it is busy.

use std::collections::HashMap;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

/// A program with one of these names is a shell still, also when it is not the one that started.
const SHELLS: [&str; 10] = [
    "bash", "zsh", "fish", "sh", "dash", "ksh", "mksh", "tcsh", "csh", "nu",
];

#[derive(Default)]
pub struct Table {
    names: HashMap<u32, String>,
    children: HashMap<u32, Vec<u32>>,
}

/// What runs in a terminal besides its shell.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Running {
    pub busy: bool,
    pub command: Option<String>,
}

fn command_name(raw: &str, windows: bool) -> Option<String> {
    let mut name = raw.trim();
    for (open, close) in [('[', ']'), ('(', ')')] {
        if let Some(inner) = name
            .strip_prefix(open)
            .and_then(|name| name.strip_suffix(close))
        {
            name = inner.trim();
        }
    }
    let separators: &[char] = if windows { &['/', '\\'] } else { &['/'] };
    let mut name = name.rsplit(separators).next().unwrap_or(name).trim();
    if windows
        && let Some(cut) = name.len().checked_sub(4)
        && name
            .get(cut..)
            .is_some_and(|end| end.eq_ignore_ascii_case(".exe"))
    {
        name = &name[..cut];
    }
    (!name.is_empty()).then(|| name.to_owned())
}

impl Table {
    pub fn read(system: &mut System) -> Self {
        let kind = ProcessRefreshKind::nothing().without_tasks();
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
        let mut table = Table::default();
        for (pid, process) in system.processes() {
            let name = process.name().to_string_lossy().into_owned();
            let parent = process.parent().map_or(0, |parent| parent.as_u32());
            table.add(pid.as_u32(), parent, name);
        }
        table
    }

    fn add(&mut self, pid: u32, parent: u32, name: String) {
        self.names.insert(pid, name);
        self.children.entry(parent).or_default().push(pid);
    }

    fn below(&self, pid: u32) -> &[u32] {
        self.children.get(&pid).map_or(&[], Vec::as_slice)
    }

    pub fn inspect(
        &self,
        terminal: u32,
        shell: &str,
        foreground: Option<u32>,
        windows: bool,
    ) -> Running {
        let name = |pid: u32| command_name(self.names.get(&pid)?, windows);
        let own = name(terminal);
        // `exec` puts a command in the place of the shell.
        let replaced = !windows
            && own.as_ref().is_some_and(|own| {
                Some(own) != command_name(shell, windows).as_ref()
                    && !SHELLS.contains(&own.trim_start_matches('-'))
            });
        let command = if replaced {
            Some(terminal)
        } else {
            // Some prompts start a copy of the shell for a moment, which is not a command.
            self.below(terminal).iter().copied().find(|pid| {
                windows
                    || own.is_none()
                    || name(*pid) != own
                    || !self.below(*pid).is_empty()
                    || foreground != Some(terminal)
            })
        };
        Running {
            busy: command.is_some(),
            command: command.and_then(name),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_command_and_not_the_shell() {
        let mut table = Table::default();
        for (pid, parent, name) in [
            (1, 0, "init"),
            (10, 1, "bash"),
            (20, 1, "bash"),
            (21, 20, "node"),
            (30, 1, "bash"),
            (31, 30, "bash"),
            (40, 1, "vim"),
            (50, 1, "pwsh.exe"),
            (51, 50, "C:\\a\\Pwsh.EXE"),
        ] {
            table.add(pid, parent, name.into());
        }
        let look = |pid, foreground, windows| {
            let found = table.inspect(pid, "/bin/bash", Some(foreground), windows);
            (found.busy, found.command)
        };
        assert_eq!(look(10, 10, false), (false, None));
        assert_eq!(look(20, 21, false), (true, Some("node".into())));
        assert_eq!(look(30, 30, false), (false, None));
        assert_eq!(look(30, 31, false), (true, Some("bash".into())));
        assert_eq!(look(40, 40, false), (true, Some("vim".into())));
        assert_eq!(look(50, 50, true), (true, Some("Pwsh".into())));
    }
}
