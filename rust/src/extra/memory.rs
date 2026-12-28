//! What uses the memory of this computer, for the list behind "RAM" in the bottom bar.
//! The original is `diagnostics/WindowsMemory.ts`.

use super::offer;
use crate::registry::{Outcome, Registry};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

const AGENTS: [&str; 8] = [
    "claude",
    "codex",
    "agy",
    "cursor-agent",
    "opencode",
    "gemini",
    "grok",
    "kiro-cli",
];
const SHELLS: [&str; 7] = [
    "cmd",
    "powershell",
    "pwsh",
    "bash",
    "wsl",
    "openconsole",
    "conhost",
];

/// Private memory, as the Task Manager shows it: adding up working sets would count shared pages once
/// for each program. The question leaves itself out.
#[cfg(windows)]
const LIST_MEMORY_SCRIPT: &str = concat!(
    "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false); ",
    "Get-CimInstance Win32_PerfRawData_PerfProc_Process ",
    "-Property Name,IDProcess,CreatingProcessID,WorkingSetPrivate -ErrorAction Stop | ",
    "Where-Object { $_.IDProcess -gt 0 -and $_.IDProcess -ne $PID } | ",
    "ForEach-Object { '{0}|{1}|{2}|{3}' -f ",
    "$_.IDProcess, $_.CreatingProcessID, $_.WorkingSetPrivate, $_.Name }",
);

#[derive(Debug, PartialEq)]
struct Row {
    pid: u32,
    parent: u32,
    bytes: u64,
    name: String,
}

pub fn register(registry: &mut Registry) {
    offer(registry, "server.getProcessDiagnostics", |_| read());
}

async fn read() -> Outcome {
    let server = std::process::id();
    let entries = summary(&rows().await, server);
    let total: u64 = entries
        .iter()
        .filter_map(|it| it["rssBytes"].as_u64())
        .sum();
    let answer = json!({
        "serverPid": server,
        "readAt": crate::time::now(),
        "processCount": entries.len(),
        "totalRssBytes": total,
        "totalCpuPercent": 0,
        "processes": entries,
        "error": { "_tag": "None" },
    });
    Ok(Ok(answer.to_string()))
}

/// Every program of a Windows computer; none when it cannot be read.
#[cfg(windows)]
async fn rows() -> Vec<Row> {
    use super::process::{Limits, command, run};
    let shell = super::process::system32(r"WindowsPowerShell\v1.0\powershell.exe");
    let mut question = command(shell, &std::env::temp_dir());
    question.args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        LIST_MEMORY_SCRIPT,
    ]);
    let limits = Limits {
        time: std::time::Duration::from_secs(20),
        bytes: 262_144,
    };
    match run(question, None, limits).await {
        Ok(Some(done)) if done.code == Some(0) && !done.truncated => parse(&done.text()),
        _ => Vec::new(),
    }
}

/// Elsewhere shared pages count once for each program, so these numbers are only a rough guide.
#[cfg(not(windows))]
async fn rows() -> Vec<Row> {
    let work = || {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
        let mut system = System::new();
        let kind = ProcessRefreshKind::nothing().with_memory().without_tasks();
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
        let row = |it: &sysinfo::Process| Row {
            pid: it.pid().as_u32(),
            parent: it.parent().map_or(0, sysinfo::Pid::as_u32),
            bytes: it.memory(),
            name: it.name().to_string_lossy().into_owned(),
        };
        system.processes().values().map(row).collect()
    };
    tokio::task::spawn_blocking(work).await.unwrap_or_default()
}

#[cfg_attr(
    not(windows),
    allow(dead_code, reason = "only Windows answers in this form")
)]
fn parse(output: &str) -> Vec<Row> {
    let row = |line: &str| {
        let mut parts = line.trim().splitn(4, '|');
        let mut number = || parts.next()?.parse::<u64>().ok();
        let (pid, parent, bytes) = (number()?, number()?, number()?);
        let name = parts.next()?;
        // Windows numbers programs that share a name: "node", "node#1".
        let name = match name.rsplit_once('#') {
            Some((name, count))
                if !count.is_empty() && count.bytes().all(|it| it.is_ascii_digit()) =>
            {
                name
            }
            _ => name,
        };
        let name = name.trim();
        (!name.is_empty()).then(|| Row {
            pid: pid as u32,
            parent: parent as u32,
            bytes,
            name: name.to_owned(),
        })
    };
    output.lines().filter_map(row).collect()
}

/// One entry for each program and group, the largest first. `status` is the group.
fn summary(rows: &[Row], server: u32) -> Vec<Value> {
    let known: HashMap<u32, &Row> = rows.iter().map(|row| (row.pid, row)).collect();
    // The program, what started it, and so on. Windows uses numbers again, so this can go in circles.
    let line_of = |pid: u32| {
        let (mut line, mut seen) = (Vec::new(), HashSet::new());
        let mut next = known.get(&pid);
        while let Some(row) = next.filter(|row| seen.insert(row.pid)) {
            line.push(*row);
            next = known.get(&row.parent);
        }
        line
    };
    let is_one_of = |names: &[&str], row: &Row| names.contains(&row.name.to_lowercase().as_str());
    let group_of = |row: &Row| {
        let line = line_of(row.pid);
        let Some(place) = line.iter().position(|it| it.pid == server) else {
            return ("other", row.name.clone());
        };
        let started = &line[..place];
        // The shells and tools of an agent count towards the agent.
        if let Some(agent) = started.iter().find(|it| is_one_of(&AGENTS, it)) {
            return ("agent", agent.name.to_lowercase());
        }
        let is_terminal = |it: &&&Row| it.parent == server && is_one_of(&SHELLS, it);
        match started.iter().find(is_terminal) {
            Some(_) => ("terminal", "terminal".to_owned()),
            None => ("server", "server".to_owned()),
        }
    };
    let mut totals: HashMap<(&str, String), (String, u64, Vec<u32>)> = HashMap::new();
    for row in rows {
        let (group, name) = group_of(row);
        let total = totals.entry((group, name.to_lowercase()));
        let (_, bytes, pids) = total.or_insert_with(|| (name, 0, Vec::new()));
        *bytes += row.bytes;
        pids.push(row.pid);
    }
    let mut totals: Vec<_> = totals.into_iter().collect();
    totals
        .sort_by(|(one, (_, less, _)), (other, (_, more, _))| more.cmp(less).then(one.cmp(other)));
    let entry = |((group, _), (name, bytes, pids)): ((&str, String), (String, u64, Vec<u32>))| {
        json!({
            "pid": pids[0],
            "startTimeMs": 0,
            "ppid": 0,
            "pgid": { "_tag": "None" },
            "status": group,
            "cpuPercent": 0,
            "rssBytes": bytes,
            "elapsed": "0:00",
            "command": name,
            "name": name,
            "depth": 0,
            "childPids": pids[1..],
        })
    };
    totals.into_iter().map(entry).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_put_together_by_what_started_them() {
        let output = "4|0|100|System\r\n10|4|1000|slop-factory\r\n11|10|300|msedgewebview2\r\n\
            12|10|50|cmd\r\n13|12|400|Claude\r\n14|13|20|bash#1\r\n15|10|60|powershell\r\n\
            16|15|5|node\r\n20|4|700|chrome\r\n21|20|900|chrome#12\r\nno line\r\n22|23|1|a\r\n23|22|2|b\r\n\
            24|4|7|c#sharp\r\n";
        let rows = parse(output);
        assert_eq!(rows.len(), 13);
        let entries = summary(&rows, 10);
        let line = |it: &Value| {
            let text = |key: &str| it[key].as_str().unwrap().to_owned();
            (
                text("status"),
                text("name"),
                it["rssBytes"].as_u64().unwrap(),
            )
        };
        let found: Vec<_> = entries.iter().map(line).collect();
        let entry = |group: &str, name: &str, bytes| (group.to_owned(), name.to_owned(), bytes);
        assert_eq!(
            found,
            [
                entry("other", "chrome", 1600),
                entry("server", "server", 1300),
                entry("agent", "claude", 420),
                entry("terminal", "terminal", 115),
                entry("other", "System", 100),
                entry("other", "c#sharp", 7),
                entry("other", "b", 2),
                entry("other", "a", 1),
            ]
        );
        assert_eq!(entries[0]["childPids"], json!([21]));
    }
}
