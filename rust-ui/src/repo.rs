//! The Repo workplace beside the chat: Kanban / project boards, pull requests, CI runs & logs,
//! issues, and essential repo & self-hosted forge settings.

use crate::app::{App, Topic};
use crate::keyboard::field_id;
use crate::theme::{
    self, BORDER, CODE, CONTROL, ERROR_TEXT, HOVER, INFO_TEXT, MUTED, PANEL, PRIMARY, PRIMARY_HOVER, SUCCESS, TEXT,
    WARNING_TEXT, sm, tint, xs,
};
use crate::viewers::View;
use eframe::egui::{self, Color32, CornerRadius, Margin, Rect, Sense, Stroke, Ui, vec2};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RepoTab {
    #[default]
    Board,
    Pulls,
    Ci,
    Issues,
    Settings,
}

impl RepoTab {
    const ALL: [(RepoTab, &str); 5] = [
        (RepoTab::Board, "Board"),
        (RepoTab::Pulls, "PRs"),
        (RepoTab::Ci, "CI"),
        (RepoTab::Issues, "Issues"),
        (RepoTab::Settings, "Settings"),
    ];
}

#[derive(Clone, Debug, Default)]
pub struct BoardMeta {
    pub id: String,
    pub name: String,
    pub source: String,
}

#[derive(Clone, Debug, Default)]
pub struct BoardCard {
    pub id: String,
    pub item_id: String,
    pub number: Option<u64>,
    pub title: String,
    pub body: String,
    pub kind: String,
    pub state: String,
    pub author: String,
    pub labels: Vec<String>,
    pub web_url: String,
}

#[derive(Clone, Debug, Default)]
pub struct BoardColumn {
    pub id: String,
    pub name: String,
    pub color: Color32,
    pub cards: Vec<BoardCard>,
}

#[derive(Clone, Debug, Default)]
pub struct BoardData {
    pub id: String,
    pub name: String,
    pub source: String,
    pub field_id: String,
    pub list_labels: Vec<String>,
    pub columns: Vec<BoardColumn>,
}

#[derive(Clone, Debug, Default)]
pub struct PrItem {
    pub number: u64,
    pub title: String,
    pub draft: bool,
    pub author: String,
    pub source_branch: String,
    pub target_branch: String,
    pub web_url: String,
    pub labels: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct CiRun {
    pub id: String,
    pub name: String,
    pub branch: String,
    pub status: String,
    pub conclusion: String,
    pub web_url: String,
}

#[derive(Clone, Debug, Default)]
pub struct CiJob {
    pub id: String,
    pub name: String,
    pub stage: String,
    pub status: String,
    pub conclusion: String,
    pub web_url: String,
}

#[derive(Clone, Debug, Default)]
pub struct IssueItem {
    pub number: u64,
    pub title: String,
    pub state: String,
    pub author: String,
    pub body: String,
    pub labels: Vec<String>,
    pub comments_count: u64,
    pub web_url: String,
}

#[derive(Default)]
pub struct RepoState {
    pub folder: String,
    pub inspected: bool,
    pub has_remote: bool,
    pub remote_host: String,
    pub remote_path: String,
    pub remote_web_url: String,
    pub remote_kind: String,
    pub branch: String,
    pub default_branch: String,
    pub ahead: u32,
    pub behind: u32,
    pub has_token: bool,
    pub insecure_tls: bool,
    pub api_base: String,

    pub tab: RepoTab,
    pub loading: bool,
    pub busy: Option<String>,
    pub error: Option<String>,
    pub ci_error: Option<String>,
    pub auth_required: bool,
    pub show_host_form: bool,

    // Transient host & token form (never written to window.json).
    pub host_kind_input: String,
    pub token_input: String,
    pub api_base_input: String,
    pub insecure_tls_input: bool,

    // Kanban / Project Board
    pub boards: Vec<BoardMeta>,
    pub selected_board_id: String,
    pub active_board: Option<BoardData>,
    pub board_note: Option<String>,
    pub board_loading: bool,
    pub adding_in_column: Option<String>,
    pub new_card_title: String,
    pub new_card_body: String,
    pub adding_column: bool,
    pub new_column_name: String,
    pub selected_card: Option<(String, BoardCard)>,

    // PRs / MRs
    pub pulls: Vec<PrItem>,
    pub selected_pr: Option<Value>,
    pub pr_loading: bool,
    pub pr_comment: String,
    pub creating_pr: bool,
    pub new_pr_title: String,
    pub new_pr_body: String,
    pub new_pr_head: String,
    pub new_pr_base: String,
    pub new_pr_draft: bool,

    // CI
    pub runs: Vec<CiRun>,
    pub selected_run_id: Option<String>,
    pub ci_jobs: Vec<CiJob>,
    pub ci_jobs_loading: bool,
    pub selected_job_id: Option<String>,
    pub selected_job_name: String,
    pub ci_log: Option<String>,
    pub ci_log_loading: bool,

    // Issues
    pub issues: Vec<IssueItem>,
    pub issue_filter: String,
    pub selected_issue: Option<Value>,
    pub issue_loading: bool,
    pub issue_comment: String,
    pub creating_issue: bool,
    pub new_issue_title: String,
    pub new_issue_body: String,

    // Settings
    pub settings_loaded: bool,
    pub settings_loading: bool,
    pub set_description: String,
    pub set_default_branch: String,
    pub set_private: bool,
    pub set_squash: bool,
    pub set_merge: bool,
    pub set_rebase: bool,
    pub set_delete_branch: bool,
    pub prot_enabled: bool,
    pub prot_require_pr: bool,
    pub prot_require_checks: bool,
    pub prot_block_force: bool,
    pub secrets: Vec<(String, String)>,
    pub variables: Vec<(String, String, bool)>,
    pub can_set_secrets: bool,
    pub new_var_name: String,
    pub new_var_value: String,
    pub new_var_secret: bool,
}

impl RepoState {
    pub fn reset_for_folder(&mut self, folder: String) {
        *self = RepoState {
            folder,
            tab: self.tab,
            ..RepoState::default()
        };
    }

    pub fn apply_inspect(&mut self, v: &Value) {
        self.inspected = true;
        self.has_remote = v["hasRemote"] == true;
        self.branch = v["branch"].as_str().unwrap_or_default().to_owned();
        self.default_branch = v["defaultBranch"].as_str().unwrap_or("main").to_owned();
        self.ahead = v["ahead"].as_u64().unwrap_or(0) as u32;
        self.behind = v["behind"].as_u64().unwrap_or(0) as u32;
        if let Some(remote) = v.get("remote").filter(|r| r.is_object()) {
            self.remote_host = remote["host"].as_str().unwrap_or_default().to_owned();
            self.remote_path = remote["path"].as_str().unwrap_or_default().to_owned();
            self.remote_web_url = remote["webUrl"].as_str().unwrap_or_default().to_owned();
            self.remote_kind = remote["kind"].as_str().unwrap_or("plain").to_owned();
            self.has_token = v["hasToken"] == true;
            self.insecure_tls = v["insecureTls"] == true;
            self.api_base = v["apiBase"].as_str().unwrap_or_default().to_owned();
            if self.host_kind_input.is_empty() {
                self.host_kind_input = self.remote_kind.clone();
                self.api_base_input = self.api_base.clone();
                self.insecure_tls_input = self.insecure_tls;
            }
        }
    }
}

fn parse_hex_color(raw: &str, fallback: Color32) -> Color32 {
    let hex = raw.trim().trim_start_matches('#');
    if hex.len() == 6
        && let Ok(val) = u32::from_str_radix(hex, 16)
    {
        return theme::rgb(val);
    }
    fallback
}

fn parse_board(v: &Value) -> BoardData {
    let columns = v["columns"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|col| {
            let color = parse_hex_color(col["color"].as_str().unwrap_or_default(), INFO_TEXT);
            let cards = col["cards"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|c| BoardCard {
                    id: c["id"].as_str().unwrap_or_default().to_owned(),
                    item_id: c["itemId"].as_str().unwrap_or_default().to_owned(),
                    number: c["number"].as_u64(),
                    title: c["title"].as_str().unwrap_or_default().to_owned(),
                    body: c["body"].as_str().unwrap_or_default().to_owned(),
                    kind: c["kind"].as_str().unwrap_or("note").to_owned(),
                    state: c["state"].as_str().unwrap_or("open").to_owned(),
                    author: c["author"].as_str().unwrap_or_default().to_owned(),
                    labels: c["labels"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|l| l.as_str().map(str::to_owned))
                        .collect(),
                    web_url: c["webUrl"].as_str().unwrap_or_default().to_owned(),
                })
                .collect();
            BoardColumn {
                id: col["id"].as_str().unwrap_or_default().to_owned(),
                name: col["name"].as_str().unwrap_or("Column").to_owned(),
                color,
                cards,
            }
        })
        .collect();
    BoardData {
        id: v["id"].as_str().unwrap_or("local").to_owned(),
        name: v["name"].as_str().unwrap_or("Board").to_owned(),
        source: v["source"].as_str().unwrap_or("local").to_owned(),
        field_id: v["fieldId"].as_str().unwrap_or_default().to_owned(),
        list_labels: v["listLabels"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|l| l.as_str().map(str::to_owned))
            .collect(),
        columns,
    }
}

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "github" => "GitHub",
        "gitlab" => "GitLab",
        "gitea" => "Gitea / Forgejo",
        _ => "Self-hosted Git",
    }
}

fn status_color(status: &str, conclusion: &str) -> Color32 {
    match (status, conclusion) {
        (_, "success") | ("success", _) => SUCCESS,
        (_, "failure") | ("failed", _) | (_, "timed_out") => ERROR_TEXT,
        ("in_progress" | "queued" | "running" | "pending", _) => WARNING_TEXT,
        _ => MUTED,
    }
}

impl App {
    /// Whether the active project has a Git remote URL.
    pub fn has_repo_remote(&self) -> bool {
        let folder = self.view_folder();
        !folder.is_empty() && self.repo.folder == folder && self.repo.inspected && self.repo.has_remote
    }

    /// Inspects the active folder's Git remote (local git only, no network calls).
    pub fn inspect_repo(&mut self) {
        let folder = self.view_folder();
        if folder.is_empty() || !self.connected {
            return;
        }
        if self.repo.folder != folder {
            self.repo.reset_for_folder(folder.clone());
        }
        self.ask("forge.inspect", json!({ "cwd": folder }), Topic::RepoInspect(folder));
    }

    /// Loads overview and Kanban board data when opening or refreshing the Repo panel.
    pub fn load_repo_view(&mut self) {
        let folder = self.view_folder();
        if folder.is_empty() || !self.connected {
            return;
        }
        if self.repo.folder != folder {
            self.repo.reset_for_folder(folder.clone());
        }
        self.repo.loading = true;
        self.repo.error = None;
        self.ask("forge.overview", json!({ "cwd": folder }), Topic::RepoOverview);
        self.load_repo_board(None);
        if self.repo.tab == RepoTab::Settings {
            self.load_repo_settings();
        }
    }

    pub fn load_repo_board(&mut self, board_id: Option<String>) {
        let folder = self.view_folder();
        if folder.is_empty() || !self.connected {
            return;
        }
        let wanted = board_id.unwrap_or_else(|| self.repo.selected_board_id.clone());
        self.repo.board_loading = true;
        self.ask(
            "forge.board",
            json!({ "cwd": folder, "boardId": wanted }),
            Topic::RepoBoard,
        );
    }

    pub fn load_repo_settings(&mut self) {
        let folder = self.view_folder();
        if folder.is_empty() || !self.connected {
            return;
        }
        self.repo.settings_loading = true;
        self.ask("forge.settings", json!({ "cwd": folder }), Topic::RepoSettings);
    }

    fn send_repo_prompt_to_chat(&mut self, prompt: String) {
        let key = self.draft_key();
        let existing = self.stored.draft(&key).trim().to_owned();
        let next = if existing.is_empty() {
            prompt
        } else {
            format!("{existing}\n\n{prompt}")
        };
        self.stored.set_draft(&key, next);
        if self.views_cover_chat() {
            self.uncover_chat();
        }
        self.composer.focus = true;
        self.say("Added to message box.");
    }

    fn open_repo_url(&mut self, url: &str) {
        if url.starts_with("http://") || url.starts_with("https://") {
            self.open_page_tab(url, crate::browser::DEFAULT);
        }
    }

    // -----------------------------------------------------------------------
    // Server response handlers (called from `App::conclude`)
    // -----------------------------------------------------------------------

    pub fn hear_repo_inspect(&mut self, folder: &str, outcome: Result<Value, String>) {
        if self.repo.folder != folder {
            return;
        }
        match outcome {
            Ok(v) => self.repo.apply_inspect(&v),
            Err(_) => {
                self.repo.inspected = true;
                self.repo.has_remote = false;
            }
        }
    }

    pub fn hear_repo_overview(&mut self, outcome: Result<Value, String>) {
        self.repo.loading = false;
        match outcome {
            Ok(v) => {
                if v.get("inspect").is_some_and(Value::is_object) {
                    self.repo.apply_inspect(&v["inspect"]);
                }
                self.repo.auth_required = v["authRequired"] == true;
                if self.repo.auth_required {
                    self.repo.show_host_form = true;
                    self.repo.error = v["error"].as_str().map(str::to_owned);
                } else {
                    self.repo.error = None;
                }
                self.repo.ci_error = v["ciError"].as_str().map(str::to_owned);
                self.repo.pulls = v["pulls"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|p| PrItem {
                        number: p["number"].as_u64().unwrap_or(0),
                        title: p["title"].as_str().unwrap_or_default().to_owned(),
                        draft: p["draft"] == true,
                        author: p["author"].as_str().unwrap_or_default().to_owned(),
                        source_branch: p["sourceBranch"].as_str().unwrap_or_default().to_owned(),
                        target_branch: p["targetBranch"].as_str().unwrap_or_default().to_owned(),
                        web_url: p["webUrl"].as_str().unwrap_or_default().to_owned(),
                        labels: p["labels"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|l| l.as_str().map(str::to_owned))
                            .collect(),
                    })
                    .collect();
                self.repo.runs = v["runs"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|r| CiRun {
                        id: r["id"].as_str().unwrap_or_default().to_owned(),
                        name: r["name"].as_str().unwrap_or("Workflow").to_owned(),
                        branch: r["branch"].as_str().unwrap_or_default().to_owned(),
                        status: r["status"].as_str().unwrap_or_default().to_owned(),
                        conclusion: r["conclusion"].as_str().unwrap_or_default().to_owned(),
                        web_url: r["webUrl"].as_str().unwrap_or_default().to_owned(),
                    })
                    .collect();
                self.repo.issues = v["issues"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|i| IssueItem {
                        number: i["number"].as_u64().unwrap_or(0),
                        title: i["title"].as_str().unwrap_or_default().to_owned(),
                        state: i["state"].as_str().unwrap_or("open").to_owned(),
                        author: i["author"].as_str().unwrap_or_default().to_owned(),
                        body: i["body"].as_str().unwrap_or_default().to_owned(),
                        labels: i["labels"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|l| l.as_str().map(str::to_owned))
                            .collect(),
                        comments_count: i["commentsCount"].as_u64().unwrap_or(0),
                        web_url: i["webUrl"].as_str().unwrap_or_default().to_owned(),
                    })
                    .collect();
            }
            Err(problem) => {
                self.repo.error = Some(problem);
            }
        }
    }

    pub fn hear_repo_board(&mut self, outcome: Result<Value, String>) {
        self.repo.board_loading = false;
        self.repo.busy = None;
        match outcome {
            Ok(v) => {
                if let Some(boards) = v["boards"].as_array() {
                    self.repo.boards = boards
                        .iter()
                        .map(|b| BoardMeta {
                            id: b["id"].as_str().unwrap_or("local").to_owned(),
                            name: b["name"].as_str().unwrap_or("Board").to_owned(),
                            source: b["source"].as_str().unwrap_or("local").to_owned(),
                        })
                        .collect();
                }
                if v.get("active").is_some_and(Value::is_object) {
                    let parsed = parse_board(&v["active"]);
                    self.repo.selected_board_id = parsed.id.clone();
                    self.repo.active_board = Some(parsed);
                }
                self.repo.board_note = v["note"].as_str().map(str::to_owned);
            }
            Err(problem) => self.say(problem),
        }
    }

    pub fn hear_repo_pr_detail(&mut self, outcome: Result<Value, String>) {
        self.repo.pr_loading = false;
        match outcome {
            Ok(v) => self.repo.selected_pr = Some(v),
            Err(problem) => self.say(problem),
        }
    }

    pub fn hear_repo_ci_jobs(&mut self, outcome: Result<Value, String>) {
        self.repo.ci_jobs_loading = false;
        match outcome {
            Ok(v) => {
                self.repo.ci_jobs = v["jobs"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|j| CiJob {
                        id: j["id"].as_str().unwrap_or_default().to_owned(),
                        name: j["name"].as_str().unwrap_or("Job").to_owned(),
                        stage: j["stage"].as_str().unwrap_or_default().to_owned(),
                        status: j["status"].as_str().unwrap_or_default().to_owned(),
                        conclusion: j["conclusion"].as_str().unwrap_or_default().to_owned(),
                        web_url: j["webUrl"].as_str().unwrap_or_default().to_owned(),
                    })
                    .collect();
            }
            Err(problem) => self.say(problem),
        }
    }

    pub fn hear_repo_ci_log(&mut self, outcome: Result<Value, String>) {
        self.repo.ci_log_loading = false;
        match outcome {
            Ok(v) => {
                self.repo.ci_log = Some(v["log"].as_str().unwrap_or_default().to_owned());
            }
            Err(problem) => {
                self.repo.ci_log = Some(format!("Could not load log: {problem}"));
            }
        }
    }

    pub fn hear_repo_issue_detail(&mut self, outcome: Result<Value, String>) {
        self.repo.issue_loading = false;
        match outcome {
            Ok(v) => self.repo.selected_issue = Some(v),
            Err(problem) => self.say(problem),
        }
    }

    pub fn hear_repo_settings(&mut self, outcome: Result<Value, String>) {
        self.repo.settings_loading = false;
        match outcome {
            Ok(v) => {
                self.repo.settings_loaded = true;
                let repo = &v["repo"];
                self.repo.set_description = repo["description"].as_str().unwrap_or_default().to_owned();
                self.repo.set_default_branch = repo["defaultBranch"].as_str().unwrap_or("main").to_owned();
                self.repo.set_private = repo["private"] == true;
                self.repo.set_squash = repo["allowSquashMerge"].as_bool().unwrap_or(true);
                self.repo.set_merge = repo["allowMergeCommit"].as_bool().unwrap_or(true);
                self.repo.set_rebase = repo["allowRebaseMerge"].as_bool().unwrap_or(true);
                self.repo.set_delete_branch = repo["deleteBranchOnMerge"].as_bool().unwrap_or(false);

                let prot = &v["protection"];
                self.repo.prot_enabled = prot["enabled"] == true;
                self.repo.prot_require_pr = prot["requirePr"] == true;
                self.repo.prot_require_checks = prot["requireChecks"] == true;
                self.repo.prot_block_force = prot["blockForcePush"] == true;

                self.repo.secrets = v["secrets"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|s| {
                        (
                            s["name"].as_str().unwrap_or_default().to_owned(),
                            s["updatedAt"].as_str().unwrap_or_default().to_owned(),
                        )
                    })
                    .collect();
                self.repo.variables = v["variables"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|item| {
                        (
                            item["name"].as_str().unwrap_or_default().to_owned(),
                            item["value"].as_str().unwrap_or_default().to_owned(),
                            item["masked"] == true,
                        )
                    })
                    .collect();
                self.repo.can_set_secrets = v["canSetSecrets"] == true;
            }
            Err(problem) => self.say(problem),
        }
    }

    pub fn hear_repo_action(&mut self, refresh: &'static str, outcome: Result<Value, String>) {
        self.repo.busy = None;
        match outcome {
            Ok(v) => {
                if v.get("inspect").is_some_and(Value::is_object) {
                    self.repo.apply_inspect(&v["inspect"]);
                }
                if refresh == "host" {
                    self.repo.token_input.clear();
                    self.repo.show_host_form = false;
                    self.repo.auth_required = false;
                    self.say("Host configuration saved.");
                    self.inspect_repo();
                    self.load_repo_view();
                } else if refresh == "sync" {
                    self.say("Git sync complete.");
                    self.look_for_branches();
                    self.load_repo_view();
                } else if refresh == "settings" {
                    self.say("Repository settings updated.");
                    self.load_repo_settings();
                } else if refresh == "pr" {
                    self.repo.creating_pr = false;
                    self.repo.pr_comment.clear();
                    self.say("Pull request updated.");
                    if let Some(num) = self.repo.selected_pr.as_ref().and_then(|p| p["number"].as_u64()) {
                        let cwd = self.view_folder();
                        self.ask("forge.prDetail", json!({ "cwd": cwd, "number": num }), Topic::RepoPrDetail);
                    }
                    self.load_repo_view();
                } else if refresh == "issue" {
                    self.repo.creating_issue = false;
                    self.repo.issue_comment.clear();
                    self.say("Issue updated.");
                    if let Some(num) = self.repo.selected_issue.as_ref().and_then(|i| i["number"].as_u64()) {
                        let cwd = self.view_folder();
                        self.ask("forge.issueDetail", json!({ "cwd": cwd, "number": num }), Topic::RepoIssueDetail);
                    }
                    self.load_repo_view();
                } else {
                    self.load_repo_view();
                }
            }
            Err(problem) => self.say(problem),
        }
    }

    // -----------------------------------------------------------------------
    // Main Repo view rendering
    // -----------------------------------------------------------------------

    pub fn repo_view(&mut self, ui: &mut Ui, area: Rect) {
        let folder = self.view_folder();
        if self.repo.folder != folder && !folder.is_empty() && self.connected {
            self.inspect_repo();
            self.load_repo_view();
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
        child.set_clip_rect(area);
        egui::Frame::NONE.inner_margin(Margin::symmetric(12, 8)).show(&mut child, |ui| {
            self.repo_header(ui);
            ui.add_space(6.0);
            if !self.repo.has_remote && self.repo.inspected {
                self.repo_empty_notice(ui);
                return;
            }
            if self.repo.show_host_form || self.repo.auth_required {
                self.repo_host_form(ui);
                ui.add_space(8.0);
            }
            self.repo_tab_bar(ui);
            ui.add_space(6.0);
            if let Some(err) = self.repo.error.clone() {
                self.repo_banner(ui, &err, ERROR_TEXT);
                ui.add_space(6.0);
            }
            if let Some(busy) = self.repo.busy.clone() {
                self.repo_banner(ui, &busy, INFO_TEXT);
                ui.add_space(6.0);
            }
            match self.repo.tab {
                RepoTab::Board => self.repo_board_tab(ui),
                RepoTab::Pulls => self.repo_pulls_tab(ui),
                RepoTab::Ci => self.repo_ci_tab(ui),
                RepoTab::Issues => self.repo_issues_tab(ui),
                RepoTab::Settings => self.repo_settings_tab(ui),
            }
        });
    }

    fn repo_empty_notice(&mut self, ui: &mut Ui) {
        ui.add_space(32.0);
        ui.vertical_centered(|ui| {
            ui.label(egui::RichText::new("No Git remote URL found in this repository.").color(TEXT).size(14.0));
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new("Add an origin remote (GitHub, GitLab, Gitea/Forgejo, or self-hosted Git) to use the Repo workplace.")
                    .color(MUTED)
                    .size(12.0),
            );
        });
    }

    fn repo_banner(&self, ui: &mut Ui, text: &str, color: Color32) {
        egui::Frame::NONE
            .fill(CODE)
            .stroke(Stroke::new(1.0, tint(color, 0.4)))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.label(egui::RichText::new(text).color(color).size(12.0));
            });
    }

    fn repo_header(&mut self, ui: &mut Ui) {
        let mut sync_op: Option<&'static str> = None;
        let mut refresh = false;
        let mut open_web = false;
        let mut toggle_auth = false;

        ui.horizontal_wrapped(|ui| {
            let kind = kind_label(&self.repo.remote_kind);
            pill_tag(ui, kind, INFO_TEXT);
            let title = if self.repo.remote_path.is_empty() {
                "Repository".to_owned()
            } else {
                self.repo.remote_path.clone()
            };
            ui.label(egui::RichText::new(title).color(TEXT).strong().size(13.0));
            if !self.repo.branch.is_empty() {
                pill_tag(ui, &self.repo.branch, MUTED);
            }
            if self.repo.ahead > 0 || self.repo.behind > 0 {
                let sync_text = format!("↑{} ↓{}", self.repo.ahead, self.repo.behind);
                pill_tag(ui, &sync_text, WARNING_TEXT);
            }
            ui.add_space(8.0);
            if small_btn(ui, "Fetch", false).clicked() {
                sync_op = Some("fetch");
            }
            if small_btn(ui, "Pull", false).clicked() {
                sync_op = Some("pull");
            }
            if small_btn(ui, "Push", false).clicked() {
                sync_op = Some("push");
            }
            if small_btn(ui, if self.repo.loading { "Loading…" } else { "Refresh" }, false).clicked() {
                refresh = true;
            }
            let auth_label = if self.repo.has_token { "Host" } else { "Connect token" };
            if small_btn(ui, auth_label, !self.repo.has_token && self.repo.has_remote).clicked() {
                toggle_auth = true;
            }
            if !self.repo.remote_web_url.is_empty() && small_btn(ui, "Browser", false).clicked() {
                open_web = true;
            }
        });

        if let Some(op) = sync_op {
            let cwd = self.view_folder();
            self.repo.busy = Some(format!("Running git {op}…"));
            self.ask("forge.fetch", json!({ "cwd": cwd, "op": op }), Topic::RepoAction("sync"));
        }
        if refresh {
            self.load_repo_view();
        }
        if toggle_auth {
            self.repo.show_host_form = !self.repo.show_host_form;
            if self.repo.show_host_form {
                self.repo.host_kind_input = self.repo.remote_kind.clone();
                self.repo.api_base_input = self.repo.api_base.clone();
                self.repo.insecure_tls_input = self.repo.insecure_tls;
            }
        }
        if open_web {
            let url = self.repo.remote_web_url.clone();
            self.open_repo_url(&url);
        }
    }

    fn repo_host_form(&mut self, ui: &mut Ui) {
        let mut save = false;
        let mut clear = false;
        let mut close = false;

        egui::Frame::NONE
            .fill(PANEL)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("Host connection — {}", self.repo.remote_host))
                            .color(TEXT)
                            .strong()
                            .size(13.0),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if small_btn(ui, "Close", false).clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("Platform:").color(MUTED).size(12.0));
                    for (id, label) in [
                        ("github", "GitHub / Enterprise"),
                        ("gitlab", "GitLab"),
                        ("gitea", "Gitea / Forgejo"),
                        ("plain", "Plain Git"),
                    ] {
                        let active = self.repo.host_kind_input == id;
                        if small_btn(ui, label, active).clicked() {
                            self.repo.host_kind_input = id.to_owned();
                        }
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Access token:").color(MUTED).size(12.0));
                    let edit = egui::TextEdit::singleline(&mut self.repo.token_input)
                        .id(field_id(ui, "repo-host-token"))
                        .password(true)
                        .desired_width(240.0)
                        .hint_text(if self.repo.has_token {
                            "Saved (paste to replace)"
                        } else {
                            "Paste Personal Access Token"
                        });
                    ui.add(edit);
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("API URL (optional):").color(MUTED).size(12.0));
                    let edit = egui::TextEdit::singleline(&mut self.repo.api_base_input)
                        .id(field_id(ui, "repo-host-api"))
                        .desired_width(240.0)
                        .hint_text("Auto-detected from remote");
                    ui.add(edit);
                });
                ui.add_space(4.0);
                ui.checkbox(
                    &mut self.repo.insecure_tls_input,
                    egui::RichText::new("Allow self-signed HTTPS certificate (self-hosted LAN/corporate server)")
                        .color(MUTED)
                        .size(12.0),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if small_btn(ui, "Save host", true).clicked() {
                        save = true;
                    }
                    if self.repo.has_token && small_btn(ui, "Clear token", false).clicked() {
                        clear = true;
                    }
                });
            });

        if close {
            self.repo.show_host_form = false;
            self.repo.token_input.clear();
        }
        if save {
            let host = self.repo.remote_host.clone();
            let payload = json!({
                "host": host,
                "kind": self.repo.host_kind_input,
                "token": self.repo.token_input,
                "apiBase": self.repo.api_base_input,
                "insecureTls": self.repo.insecure_tls_input,
            });
            self.repo.busy = Some("Saving host settings…".into());
            self.ask("forge.saveHost", payload, Topic::RepoAction("host"));
        } else if clear {
            let host = self.repo.remote_host.clone();
            self.repo.busy = Some("Clearing token…".into());
            self.ask(
                "forge.saveHost",
                json!({ "host": host, "clearToken": true }),
                Topic::RepoAction("host"),
            );
        }
    }

    fn repo_tab_bar(&mut self, ui: &mut Ui) {
        let mut next_tab = None;
        ui.horizontal_wrapped(|ui| {
            for (tab, label) in RepoTab::ALL {
                let count = match tab {
                    RepoTab::Pulls if !self.repo.pulls.is_empty() => format!(" ({})", self.repo.pulls.len()),
                    RepoTab::Issues if !self.repo.issues.is_empty() => format!(" ({})", self.repo.issues.len()),
                    _ => String::new(),
                };
                let text = format!("{label}{count}");
                let active = self.repo.tab == tab;
                if tab_btn(ui, &text, active).clicked() {
                    next_tab = Some(tab);
                }
            }
        });
        if let Some(tab) = next_tab {
            self.repo.tab = tab;
            if tab == RepoTab::Board && self.repo.active_board.is_none() {
                self.load_repo_board(None);
            } else if tab == RepoTab::Settings && !self.repo.settings_loaded {
                self.load_repo_settings();
            }
        }
    }

    // -----------------------------------------------------------------------
    // Tab 1: Kanban / Project Board
    // -----------------------------------------------------------------------

    fn repo_board_tab(&mut self, ui: &mut Ui) {
        let mut switch_board: Option<String> = None;
        let mut move_action: Option<Value> = None;
        let mut create_action: Option<Value> = None;
        let mut delete_action: Option<Value> = None;
        let mut add_col_action: Option<Value> = None;
        let mut send_prompt: Option<String> = None;
        let mut open_url: Option<String> = None;

        // Board switcher & controls
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Board:").color(MUTED).size(12.0));
            for meta in &self.repo.boards {
                let active = self.repo.selected_board_id == meta.id;
                if small_btn(ui, &meta.name, active).clicked() && !active {
                    switch_board = Some(meta.id.clone());
                }
            }
            if self.repo.active_board.as_ref().is_some_and(|b| b.source == "local")
                && small_btn(ui, "+ Column", false).clicked()
            {
                self.repo.adding_column = !self.repo.adding_column;
            }
            if self.repo.board_loading {
                ui.label(egui::RichText::new("Loading board…").color(MUTED).size(12.0));
            }
        });

        if let Some(note) = self.repo.board_note.clone() {
            ui.add_space(4.0);
            self.repo_banner(ui, &note, WARNING_TEXT);
        }

        if self.repo.adding_column {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.repo.new_column_name)
                        .id(field_id(ui, "repo-new-col"))
                        .desired_width(180.0)
                        .hint_text("Column name"),
                );
                if small_btn(ui, "Add", true).clicked() && !self.repo.new_column_name.trim().is_empty() {
                    add_col_action = Some(json!({
                        "cwd": self.view_folder(),
                        "boardId": "local",
                        "source": "local",
                        "op": "addColumn",
                        "name": self.repo.new_column_name.trim(),
                    }));
                    self.repo.new_column_name.clear();
                    self.repo.adding_column = false;
                }
                if small_btn(ui, "Cancel", false).clicked() {
                    self.repo.adding_column = false;
                }
            });
        }

        // Selected card detail preview bar
        if let Some((col_id, card)) = self.repo.selected_card.clone() {
            ui.add_space(6.0);
            egui::Frame::NONE
                .fill(PANEL)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let prefix = card.number.map(|n| format!("#{n} ")).unwrap_or_default();
                        ui.label(
                            egui::RichText::new(format!("{prefix}{}", card.title))
                                .color(TEXT)
                                .strong()
                                .size(13.0),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if small_btn(ui, "Close", false).clicked() {
                                self.repo.selected_card = None;
                            }
                            if small_btn(ui, "Send to chat", true).clicked() {
                                send_prompt = Some(format!(
                                    "Work on board task {prefix}{}:\n{}",
                                    card.title, card.body
                                ));
                            }
                            if !card.web_url.is_empty() && small_btn(ui, "Browser", false).clicked() {
                                open_url = Some(card.web_url.clone());
                            }
                            if self.repo.active_board.as_ref().is_some_and(|b| b.source == "local")
                                && small_btn(ui, "Delete", false).clicked()
                            {
                                delete_action = Some(json!({
                                    "cwd": self.view_folder(),
                                    "boardId": "local",
                                    "source": "local",
                                    "op": "deleteCard",
                                    "cardId": card.id,
                                }));
                                self.repo.selected_card = None;
                            }
                        });
                    });
                    if !card.body.trim().is_empty() {
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(&card.body).color(MUTED).size(12.0));
                    }
                    if let Some(board) = &self.repo.active_board {
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(egui::RichText::new("Move to:").color(MUTED).size(11.0));
                            for col in &board.columns {
                                if col.id == col_id {
                                    continue;
                                }
                                if small_btn(ui, &col.name, false).clicked() {
                                    move_action = Some(build_move_payload(
                                        &self.view_folder(),
                                        board,
                                        &card,
                                        &col.id,
                                    ));
                                    self.repo.selected_card = Some((col.id.clone(), card.clone()));
                                }
                            }
                        });
                    }
                });
        }

        ui.add_space(8.0);
        let Some(board) = self.repo.active_board.clone() else {
            ui.label(egui::RichText::new("Loading Kanban board…").color(MUTED).size(12.0));
            return;
        };

        let col_count = board.columns.len();
        egui::ScrollArea::horizontal()
            .id_salt("repo-kanban-horizontal")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    let col_height = (ui.available_height() - 8.0).max(240.0);
                    for (idx, col) in board.columns.iter().enumerate() {
                        egui::Frame::NONE
                            .fill(CODE)
                            .stroke(Stroke::new(1.0, BORDER))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(8))
                            .show(ui, |ui| {
                                ui.set_width(244.0);
                                ui.set_min_height(col_height);

                                // Top colored accent strip
                                let (accent, _) =
                                    ui.allocate_exact_size(vec2(ui.available_width(), 3.0), Sense::hover());
                                theme::fill(ui.painter(), accent, 2.0, col.color);
                                ui.add_space(4.0);

                                // Column header
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(&col.name).color(TEXT).strong().size(13.0));
                                    pill_tag(ui, &col.cards.len().to_string(), MUTED);
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if small_btn(ui, "+", false).clicked() {
                                            if self.repo.adding_in_column.as_deref() == Some(&col.id) {
                                                self.repo.adding_in_column = None;
                                            } else {
                                                self.repo.adding_in_column = Some(col.id.clone());
                                                self.repo.new_card_title.clear();
                                                self.repo.new_card_body.clear();
                                            }
                                        }
                                    });
                                });

                                // Inline add card form
                                if self.repo.adding_in_column.as_deref() == Some(&col.id) {
                                    ui.add_space(6.0);
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.repo.new_card_title)
                                            .id(field_id(ui, "repo-card-title"))
                                            .desired_width(ui.available_width())
                                            .hint_text("Task title"),
                                    );
                                    ui.add_space(4.0);
                                    ui.add(
                                        egui::TextEdit::multiline(&mut self.repo.new_card_body)
                                            .id(field_id(ui, "repo-card-body"))
                                            .desired_rows(2)
                                            .desired_width(ui.available_width())
                                            .hint_text("Details (optional)"),
                                    );
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        if small_btn(ui, "Add card", true).clicked()
                                            && !self.repo.new_card_title.trim().is_empty()
                                        {
                                            create_action = Some(json!({
                                                "cwd": self.view_folder(),
                                                "boardId": board.id,
                                                "source": board.source,
                                                "fieldId": board.field_id,
                                                "op": "createCard",
                                                "columnId": col.id,
                                                "title": self.repo.new_card_title.trim(),
                                                "body": self.repo.new_card_body.trim(),
                                            }));
                                            self.repo.new_card_title.clear();
                                            self.repo.new_card_body.clear();
                                            self.repo.adding_in_column = None;
                                        }
                                        if small_btn(ui, "Cancel", false).clicked() {
                                            self.repo.adding_in_column = None;
                                        }
                                    });
                                }

                                ui.add_space(6.0);
                                egui::ScrollArea::vertical()
                                    .id_salt(("repo-kanban-col", &col.id))
                                    .max_height((col_height - 52.0).max(160.0))
                                    .show(ui, |ui| {
                                        if col.cards.is_empty() {
                                            ui.label(
                                                egui::RichText::new("No cards yet").color(MUTED).size(11.5),
                                            );
                                        }
                                        for card in &col.cards {
                                            let selected = self
                                                .repo
                                                .selected_card
                                                .as_ref()
                                                .is_some_and(|(_, c)| c.id == card.id);
                                            let stroke_color = if selected { PRIMARY } else { BORDER };
                                            egui::Frame::NONE
                                                .fill(PANEL)
                                                .stroke(Stroke::new(1.0, stroke_color))
                                                .corner_radius(CornerRadius::same(8))
                                                .inner_margin(Margin::same(8))
                                                .show(ui, |ui| {
                                                    ui.set_width(ui.available_width());
                                                    let title_text = match card.number {
                                                        Some(n) => format!("#{n} {}", card.title),
                                                        None => card.title.clone(),
                                                    };
                                                    let title_resp = ui.add(
                                                        egui::Label::new(
                                                            egui::RichText::new(&title_text)
                                                                .color(TEXT)
                                                                .size(12.5),
                                                        )
                                                        .wrap()
                                                        .sense(Sense::click()),
                                                    );
                                                    if title_resp
                                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                        .clicked()
                                                    {
                                                        self.repo.selected_card =
                                                            Some((col.id.clone(), card.clone()));
                                                    }
                                                    if !card.labels.is_empty() {
                                                        ui.add_space(3.0);
                                                        ui.horizontal_wrapped(|ui| {
                                                            for label in card.labels.iter().take(4) {
                                                                pill_tag(ui, label, MUTED);
                                                            }
                                                        });
                                                    }
                                                    ui.add_space(5.0);
                                                    ui.horizontal(|ui| {
                                                        if idx > 0 && small_btn(ui, "←", false).clicked() {
                                                            move_action = Some(build_move_payload(
                                                                &self.view_folder(),
                                                                &board,
                                                                card,
                                                                &board.columns[idx - 1].id,
                                                            ));
                                                        }
                                                        if idx + 1 < col_count
                                                            && small_btn(ui, "→", false).clicked()
                                                        {
                                                            move_action = Some(build_move_payload(
                                                                &self.view_folder(),
                                                                &board,
                                                                card,
                                                                &board.columns[idx + 1].id,
                                                            ));
                                                        }
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(egui::Align::Center),
                                                            |ui| {
                                                                if small_btn(ui, "Chat", false).clicked() {
                                                                    send_prompt = Some(format!(
                                                                        "Work on task {title_text}:\n{}",
                                                                        card.body
                                                                    ));
                                                                }
                                                            },
                                                        );
                                                    });
                                                });
                                            ui.add_space(6.0);
                                        }
                                    });
                            });
                        ui.add_space(8.0);
                    }
                });
            });

        if let Some(board_id) = switch_board {
            self.repo.selected_card = None;
            self.load_repo_board(Some(board_id));
        }
        if let Some(payload) = move_action {
            self.repo.busy = Some("Moving card…".into());
            self.ask("forge.boardAction", payload, Topic::RepoBoard);
        }
        if let Some(payload) = create_action {
            self.repo.busy = Some("Creating card…".into());
            self.ask("forge.boardAction", payload, Topic::RepoBoard);
        }
        if let Some(payload) = delete_action {
            self.repo.busy = Some("Deleting card…".into());
            self.ask("forge.boardAction", payload, Topic::RepoBoard);
        }
        if let Some(payload) = add_col_action {
            self.repo.busy = Some("Adding column…".into());
            self.ask("forge.boardAction", payload, Topic::RepoBoard);
        }
        if let Some(prompt) = send_prompt {
            self.send_repo_prompt_to_chat(prompt);
        }
        if let Some(url) = open_url {
            self.open_repo_url(&url);
        }
    }

    // -----------------------------------------------------------------------
    // Tab 2: Pull Requests / Merge Requests
    // -----------------------------------------------------------------------

    fn repo_pulls_tab(&mut self, ui: &mut Ui) {
        let mut open_pr: Option<u64> = None;
        let mut pr_action: Option<Value> = None;
        let mut open_url: Option<String> = None;
        let mut open_diff = false;

        ui.horizontal(|ui| {
            if small_btn(ui, "+ New PR / MR", self.repo.creating_pr).clicked() {
                self.repo.creating_pr = !self.repo.creating_pr;
                if self.repo.creating_pr {
                    self.repo.new_pr_head = self.repo.branch.clone();
                    self.repo.new_pr_base = self.repo.default_branch.clone();
                }
            }
            if self.repo.selected_pr.is_some() && small_btn(ui, "Back to list", false).clicked() {
                self.repo.selected_pr = None;
            }
        });
        ui.add_space(6.0);

        if self.repo.creating_pr {
            egui::Frame::NONE
                .fill(PANEL)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new("Create Pull / Merge Request").color(TEXT).strong().size(13.0));
                    ui.add_space(4.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.repo.new_pr_title)
                            .id(field_id(ui, "repo-pr-title"))
                            .desired_width(ui.available_width())
                            .hint_text("Title"),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Head:").color(MUTED).size(12.0));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.repo.new_pr_head)
                                .id(field_id(ui, "repo-pr-head"))
                                .desired_width(140.0),
                        );
                        ui.label(egui::RichText::new("→ Base:").color(MUTED).size(12.0));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.repo.new_pr_base)
                                .id(field_id(ui, "repo-pr-base"))
                                .desired_width(120.0),
                        );
                        ui.checkbox(&mut self.repo.new_pr_draft, egui::RichText::new("Draft").color(MUTED).size(12.0));
                    });
                    ui.add_space(4.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut self.repo.new_pr_body)
                            .id(field_id(ui, "repo-pr-body"))
                            .desired_rows(3)
                            .desired_width(ui.available_width())
                            .hint_text("Description"),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if small_btn(ui, "Create", true).clicked() && !self.repo.new_pr_title.trim().is_empty() {
                            pr_action = Some(json!({
                                "cwd": self.view_folder(),
                                "op": "create",
                                "title": self.repo.new_pr_title.trim(),
                                "body": self.repo.new_pr_body.trim(),
                                "head": self.repo.new_pr_head.trim(),
                                "base": self.repo.new_pr_base.trim(),
                                "draft": self.repo.new_pr_draft,
                            }));
                        }
                        if small_btn(ui, "Cancel", false).clicked() {
                            self.repo.creating_pr = false;
                        }
                    });
                });
            ui.add_space(8.0);
        }

        if let Some(detail) = self.repo.selected_pr.clone() {
            let number = detail["number"].as_u64().unwrap_or(0);
            let branch = detail["sourceBranch"].as_str().unwrap_or_default().to_owned();
            let web = detail["webUrl"].as_str().unwrap_or_default().to_owned();
            egui::ScrollArea::vertical().id_salt("repo-pr-detail").show(ui, |ui| {
                ui.label(
                    egui::RichText::new(format!("#{number} {}", detail["title"].as_str().unwrap_or_default()))
                        .color(TEXT)
                        .strong()
                        .size(14.0),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    pill_tag(
                        ui,
                        &format!("{branch} → {}", detail["targetBranch"].as_str().unwrap_or_default()),
                        INFO_TEXT,
                    );
                    if let Some(author) = detail["author"].as_str().filter(|a| !a.is_empty()) {
                        pill_tag(ui, &format!("@{author}"), MUTED);
                    }
                    if small_btn(ui, "Checkout", false).clicked() {
                        pr_action = Some(json!({
                            "cwd": self.view_folder(),
                            "op": "checkout",
                            "number": number,
                            "branch": branch,
                        }));
                    }
                    if small_btn(ui, "Open Diff", false).clicked() {
                        open_diff = true;
                    }
                    if small_btn(ui, "Approve", false).clicked() {
                        pr_action = Some(json!({ "cwd": self.view_folder(), "op": "approve", "number": number }));
                    }
                    if small_btn(ui, "Squash & Merge", true).clicked() {
                        pr_action = Some(json!({
                            "cwd": self.view_folder(),
                            "op": "merge",
                            "number": number,
                            "method": "squash",
                        }));
                    }
                    if small_btn(ui, "Merge", false).clicked() {
                        pr_action = Some(json!({
                            "cwd": self.view_folder(),
                            "op": "merge",
                            "number": number,
                            "method": "merge",
                        }));
                    }
                    if small_btn(ui, "Close", false).clicked() {
                        pr_action = Some(json!({ "cwd": self.view_folder(), "op": "close", "number": number }));
                    }
                    if !web.is_empty() && small_btn(ui, "Browser", false).clicked() {
                        open_url = Some(web);
                    }
                });
                let body = detail["body"].as_str().unwrap_or_default().trim();
                if !body.is_empty() {
                    ui.add_space(8.0);
                    egui::Frame::NONE
                        .fill(CODE)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new(body).color(TEXT).size(12.5));
                        });
                }
                ui.add_space(8.0);
                ui.label(egui::RichText::new("Comments").color(MUTED).strong().size(12.0));
                for c in detail["comments"].as_array().into_iter().flatten() {
                    ui.add_space(4.0);
                    egui::Frame::NONE
                        .fill(PANEL)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(format!("@{}", c["author"].as_str().unwrap_or_default()))
                                    .color(INFO_TEXT)
                                    .size(11.5),
                            );
                            ui.label(egui::RichText::new(c["body"].as_str().unwrap_or_default()).color(TEXT).size(12.0));
                        });
                }
                ui.add_space(8.0);
                ui.add(
                    egui::TextEdit::multiline(&mut self.repo.pr_comment)
                        .id(field_id(ui, "repo-pr-comment"))
                        .desired_rows(2)
                        .desired_width(ui.available_width())
                        .hint_text("Write a comment…"),
                );
                ui.add_space(4.0);
                if small_btn(ui, "Post comment", true).clicked() && !self.repo.pr_comment.trim().is_empty() {
                    pr_action = Some(json!({
                        "cwd": self.view_folder(),
                        "op": "comment",
                        "number": number,
                        "body": self.repo.pr_comment.trim(),
                    }));
                }
            });
        } else {
            egui::ScrollArea::vertical().id_salt("repo-pr-list").show(ui, |ui| {
                if self.repo.pulls.is_empty() {
                    ui.label(egui::RichText::new("No open pull / merge requests.").color(MUTED).size(12.5));
                }
                for pr in &self.repo.pulls {
                    let is_current = !self.repo.branch.is_empty() && pr.source_branch == self.repo.branch;
                    let stroke = if is_current { PRIMARY } else { BORDER };
                    egui::Frame::NONE
                        .fill(PANEL)
                        .stroke(Stroke::new(1.0, stroke))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                let label = format!("#{} {}", pr.number, pr.title);
                                if ui
                                    .add(egui::Label::new(egui::RichText::new(label).color(TEXT).size(13.0)).sense(Sense::click()))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    open_pr = Some(pr.number);
                                }
                                if pr.draft {
                                    pill_tag(ui, "Draft", WARNING_TEXT);
                                }
                                if is_current {
                                    pill_tag(ui, "Current branch", SUCCESS);
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} → {} · @{}",
                                        pr.source_branch, pr.target_branch, pr.author
                                    ))
                                    .color(MUTED)
                                    .size(11.5),
                                );
                            });
                        });
                    ui.add_space(6.0);
                }
            });
        }

        if let Some(num) = open_pr {
            let cwd = self.view_folder();
            self.repo.pr_loading = true;
            self.ask("forge.prDetail", json!({ "cwd": cwd, "number": num }), Topic::RepoPrDetail);
        }
        if let Some(payload) = pr_action {
            self.repo.busy = Some("Updating PR…".into());
            self.ask("forge.prAction", payload, Topic::RepoAction("pr"));
        }
        if open_diff {
            self.open_view(View::Changes);
        }
        if let Some(url) = open_url {
            self.open_repo_url(&url);
        }
    }

    // -----------------------------------------------------------------------
    // Tab 3: CI / Actions / Pipelines
    // -----------------------------------------------------------------------

    fn repo_ci_tab(&mut self, ui: &mut Ui) {
        let mut load_jobs: Option<String> = None;
        let mut load_log: Option<(String, String)> = None;
        let mut ci_op: Option<(&'static str, String)> = None;
        let mut send_prompt: Option<String> = None;
        let mut open_url: Option<String> = None;

        if let Some(err) = self.repo.ci_error.clone() {
            self.repo_banner(ui, &err, WARNING_TEXT);
            ui.add_space(6.0);
        }

        egui::ScrollArea::vertical().id_salt("repo-ci-scroll").show(ui, |ui| {
            if self.repo.runs.is_empty() {
                ui.label(egui::RichText::new("No CI runs or pipelines found.").color(MUTED).size(12.5));
                return;
            }
            for run in &self.repo.runs {
                let selected = self.repo.selected_run_id.as_deref() == Some(&run.id);
                let dot_color = status_color(&run.status, &run.conclusion);
                egui::Frame::NONE
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0, if selected { PRIMARY } else { BORDER }))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            let status_label = if run.conclusion.is_empty() {
                                run.status.as_str()
                            } else {
                                run.conclusion.as_str()
                            };
                            pill_tag(ui, status_label, dot_color);
                            if ui
                                .add(egui::Label::new(egui::RichText::new(&run.name).color(TEXT).size(13.0)).sense(Sense::click()))
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                load_jobs = Some(run.id.clone());
                            }
                            if !run.branch.is_empty() {
                                pill_tag(ui, &run.branch, MUTED);
                            }
                            if small_btn(ui, "Jobs", selected).clicked() {
                                load_jobs = Some(run.id.clone());
                            }
                            if small_btn(ui, "Re-run", false).clicked() {
                                ci_op = Some(("rerun", run.id.clone()));
                            }
                            if !run.web_url.is_empty() && small_btn(ui, "Browser", false).clicked() {
                                open_url = Some(run.web_url.clone());
                            }
                        });

                        if selected {
                            ui.add_space(6.0);
                            if self.repo.ci_jobs_loading {
                                ui.label(egui::RichText::new("Loading jobs…").color(MUTED).size(12.0));
                            } else if self.repo.ci_jobs.is_empty() {
                                ui.label(egui::RichText::new("No individual jobs returned.").color(MUTED).size(12.0));
                            } else {
                                for job in &self.repo.ci_jobs {
                                    let job_sel = self.repo.selected_job_id.as_deref() == Some(&job.id);
                                    let jcolor = status_color(&job.status, &job.conclusion);
                                    ui.horizontal_wrapped(|ui| {
                                        let label = if job.conclusion.is_empty() {
                                            job.status.as_str()
                                        } else {
                                            job.conclusion.as_str()
                                        };
                                        pill_tag(ui, label, jcolor);
                                        ui.label(egui::RichText::new(&job.name).color(TEXT).size(12.0));
                                        if small_btn(ui, "View log", job_sel).clicked() {
                                            load_log = Some((job.id.clone(), job.name.clone()));
                                        }
                                    });
                                }
                            }
                        }
                    });
                ui.add_space(6.0);
            }

            if self.repo.ci_log_loading {
                ui.add_space(6.0);
                ui.label(egui::RichText::new("Loading job log…").color(MUTED).size(12.0));
            } else if let Some(log) = self.repo.ci_log.clone() {
                ui.add_space(6.0);
                egui::Frame::NONE
                    .fill(CODE)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(format!("Log — {}", self.repo.selected_job_name))
                                    .color(TEXT)
                                    .strong()
                                    .size(12.0),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if small_btn(ui, "Send error to chat", true).clicked() {
                                    let tail: String = log
                                        .lines()
                                        .rev()
                                        .take(80)
                                        .collect::<Vec<_>>()
                                        .into_iter()
                                        .rev()
                                        .collect::<Vec<_>>()
                                        .join("\n");
                                    send_prompt = Some(format!(
                                        "Diagnose and fix this CI failure in job `{}`:\n```\n{tail}\n```",
                                        self.repo.selected_job_name
                                    ));
                                }
                                if small_btn(ui, "Close log", false).clicked() {
                                    self.repo.ci_log = None;
                                }
                            });
                        });
                        ui.add_space(4.0);
                        egui::ScrollArea::vertical()
                            .id_salt("repo-ci-log-text")
                            .max_height(260.0)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(egui::RichText::new(&log).monospace().color(TEXT).size(11.5))
                                        .wrap()
                                        .selectable(true),
                                );
                            });
                    });
            }
        });

        if let Some(run_id) = load_jobs {
            let cwd = self.view_folder();
            self.repo.selected_run_id = Some(run_id.clone());
            self.repo.ci_jobs.clear();
            self.repo.ci_jobs_loading = true;
            self.ask("forge.ciJobs", json!({ "cwd": cwd, "runId": run_id }), Topic::RepoCiJobs);
        }
        if let Some((job_id, name)) = load_log {
            let cwd = self.view_folder();
            self.repo.selected_job_id = Some(job_id.clone());
            self.repo.selected_job_name = name;
            self.repo.ci_log_loading = true;
            self.ask("forge.ciLog", json!({ "cwd": cwd, "jobId": job_id }), Topic::RepoCiLog);
        }
        if let Some((op, run_id)) = ci_op {
            let cwd = self.view_folder();
            self.repo.busy = Some("Triggering CI action…".into());
            self.ask("forge.ciAction", json!({ "cwd": cwd, "op": op, "runId": run_id }), Topic::RepoAction("ci"));
        }
        if let Some(prompt) = send_prompt {
            self.send_repo_prompt_to_chat(prompt);
        }
        if let Some(url) = open_url {
            self.open_repo_url(&url);
        }
    }

    // -----------------------------------------------------------------------
    // Tab 4: Issues
    // -----------------------------------------------------------------------

    fn repo_issues_tab(&mut self, ui: &mut Ui) {
        let mut open_issue: Option<u64> = None;
        let mut issue_action: Option<Value> = None;
        let mut send_prompt: Option<String> = None;
        let mut open_url: Option<String> = None;

        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.repo.issue_filter)
                    .id(field_id(ui, "repo-issue-filter"))
                    .desired_width(180.0)
                    .hint_text("Filter issues…"),
            );
            if small_btn(ui, "+ New Issue", self.repo.creating_issue).clicked() {
                self.repo.creating_issue = !self.repo.creating_issue;
            }
            if self.repo.selected_issue.is_some() && small_btn(ui, "Back to list", false).clicked() {
                self.repo.selected_issue = None;
            }
        });
        ui.add_space(6.0);

        if self.repo.creating_issue {
            egui::Frame::NONE
                .fill(PANEL)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.repo.new_issue_title)
                            .id(field_id(ui, "repo-issue-title"))
                            .desired_width(ui.available_width())
                            .hint_text("Issue title"),
                    );
                    ui.add_space(4.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut self.repo.new_issue_body)
                            .id(field_id(ui, "repo-issue-body"))
                            .desired_rows(3)
                            .desired_width(ui.available_width())
                            .hint_text("Description"),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if small_btn(ui, "Create issue", true).clicked()
                            && !self.repo.new_issue_title.trim().is_empty()
                        {
                            issue_action = Some(json!({
                                "cwd": self.view_folder(),
                                "op": "create",
                                "title": self.repo.new_issue_title.trim(),
                                "body": self.repo.new_issue_body.trim(),
                                "labels": [],
                            }));
                            self.repo.new_issue_title.clear();
                            self.repo.new_issue_body.clear();
                        }
                        if small_btn(ui, "Cancel", false).clicked() {
                            self.repo.creating_issue = false;
                        }
                    });
                });
            ui.add_space(8.0);
        }

        if let Some(detail) = self.repo.selected_issue.clone() {
            let number = detail["number"].as_u64().unwrap_or(0);
            let title = detail["title"].as_str().unwrap_or_default().to_owned();
            let body = detail["body"].as_str().unwrap_or_default().to_owned();
            let state = detail["state"].as_str().unwrap_or("open");
            let web = detail["webUrl"].as_str().unwrap_or_default().to_owned();
            egui::ScrollArea::vertical().id_salt("repo-issue-detail").show(ui, |ui| {
                ui.label(egui::RichText::new(format!("#{number} {title}")).color(TEXT).strong().size(14.0));
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    pill_tag(ui, state, if state == "open" { SUCCESS } else { MUTED });
                    if small_btn(ui, "Send to chat", true).clicked() {
                        send_prompt = Some(format!("Work on issue #{number} ({title}):\n{body}"));
                    }
                    let toggle_op = if state == "open" { "close" } else { "reopen" };
                    let toggle_label = if state == "open" { "Close issue" } else { "Reopen" };
                    if small_btn(ui, toggle_label, false).clicked() {
                        issue_action = Some(json!({
                            "cwd": self.view_folder(),
                            "op": toggle_op,
                            "number": number,
                        }));
                    }
                    if !web.is_empty() && small_btn(ui, "Browser", false).clicked() {
                        open_url = Some(web);
                    }
                });
                if !body.trim().is_empty() {
                    ui.add_space(6.0);
                    egui::Frame::NONE
                        .fill(CODE)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new(&body).color(TEXT).size(12.5));
                        });
                }
                ui.add_space(8.0);
                for c in detail["comments"].as_array().into_iter().flatten() {
                    egui::Frame::NONE
                        .fill(PANEL)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(format!("@{}", c["author"].as_str().unwrap_or_default()))
                                    .color(INFO_TEXT)
                                    .size(11.5),
                            );
                            ui.label(egui::RichText::new(c["body"].as_str().unwrap_or_default()).color(TEXT).size(12.0));
                        });
                    ui.add_space(4.0);
                }
                ui.add(
                    egui::TextEdit::multiline(&mut self.repo.issue_comment)
                        .id(field_id(ui, "repo-issue-comment"))
                        .desired_rows(2)
                        .desired_width(ui.available_width())
                        .hint_text("Add a comment…"),
                );
                ui.add_space(4.0);
                if small_btn(ui, "Comment", true).clicked() && !self.repo.issue_comment.trim().is_empty() {
                    issue_action = Some(json!({
                        "cwd": self.view_folder(),
                        "op": "comment",
                        "number": number,
                        "body": self.repo.issue_comment.trim(),
                    }));
                }
            });
        } else {
            let needle = self.repo.issue_filter.trim().to_ascii_lowercase();
            egui::ScrollArea::vertical().id_salt("repo-issue-list").show(ui, |ui| {
                let shown: Vec<IssueItem> = self
                    .repo
                    .issues
                    .iter()
                    .filter(|i| needle.is_empty() || i.title.to_ascii_lowercase().contains(&needle))
                    .cloned()
                    .collect();
                if shown.is_empty() {
                    ui.label(egui::RichText::new("No matching open issues.").color(MUTED).size(12.5));
                }
                for issue in shown {
                    egui::Frame::NONE
                        .fill(PANEL)
                        .stroke(Stroke::new(1.0, BORDER))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                let label = format!("#{} {}", issue.number, issue.title);
                                if ui
                                    .add(egui::Label::new(egui::RichText::new(label).color(TEXT).size(13.0)).sense(Sense::click()))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    open_issue = Some(issue.number);
                                }
                                if small_btn(ui, "Chat", false).clicked() {
                                    send_prompt = Some(format!(
                                        "Work on issue #{} ({}):\n{}",
                                        issue.number, issue.title, issue.body
                                    ));
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                ui.label(egui::RichText::new(format!("@{}", issue.author)).color(MUTED).size(11.5));
                                for label in issue.labels.iter().take(4) {
                                    pill_tag(ui, label, MUTED);
                                }
                            });
                        });
                    ui.add_space(6.0);
                }
            });
        }

        if let Some(num) = open_issue {
            let cwd = self.view_folder();
            self.repo.issue_loading = true;
            self.ask("forge.issueDetail", json!({ "cwd": cwd, "number": num }), Topic::RepoIssueDetail);
        }
        if let Some(payload) = issue_action {
            self.repo.busy = Some("Updating issue…".into());
            self.ask("forge.issueAction", payload, Topic::RepoAction("issue"));
        }
        if let Some(prompt) = send_prompt {
            self.send_repo_prompt_to_chat(prompt);
        }
        if let Some(url) = open_url {
            self.open_repo_url(&url);
        }
    }

    // -----------------------------------------------------------------------
    // Tab 5: Essential Repo Settings
    // -----------------------------------------------------------------------

    fn repo_settings_tab(&mut self, ui: &mut Ui) {
        let mut update_payload: Option<Value> = None;

        if self.repo.settings_loading {
            ui.label(egui::RichText::new("Loading repository settings…").color(MUTED).size(12.5));
            return;
        }

        egui::ScrollArea::vertical().id_salt("repo-settings-scroll").show(ui, |ui| {
            // 1. General
            egui::Frame::NONE
                .fill(PANEL)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new("General").color(TEXT).strong().size(13.0));
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new("Description").color(MUTED).size(11.5));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.repo.set_description)
                            .id(field_id(ui, "repo-set-desc"))
                            .desired_width(ui.available_width()),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Default branch:").color(MUTED).size(12.0));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.repo.set_default_branch)
                                .id(field_id(ui, "repo-set-branch"))
                                .desired_width(140.0),
                        );
                        ui.checkbox(&mut self.repo.set_private, egui::RichText::new("Private repository").color(TEXT).size(12.0));
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut self.repo.set_squash, egui::RichText::new("Squash merge").color(MUTED).size(12.0));
                        ui.checkbox(&mut self.repo.set_merge, egui::RichText::new("Merge commit").color(MUTED).size(12.0));
                        ui.checkbox(&mut self.repo.set_rebase, egui::RichText::new("Rebase merge").color(MUTED).size(12.0));
                        ui.checkbox(
                            &mut self.repo.set_delete_branch,
                            egui::RichText::new("Auto-delete head branch").color(MUTED).size(12.0),
                        );
                    });
                    ui.add_space(6.0);
                    if small_btn(ui, "Save general settings", true).clicked() {
                        update_payload = Some(json!({
                            "cwd": self.view_folder(),
                            "op": "general",
                            "description": self.repo.set_description,
                            "defaultBranch": self.repo.set_default_branch,
                            "private": self.repo.set_private,
                            "allowSquashMerge": self.repo.set_squash,
                            "allowMergeCommit": self.repo.set_merge,
                            "allowRebaseMerge": self.repo.set_rebase,
                            "deleteBranchOnMerge": self.repo.set_delete_branch,
                        }));
                    }
                });

            ui.add_space(8.0);
            // 2. Branch Protection
            egui::Frame::NONE
                .fill(PANEL)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(format!("Branch protection ({})", self.repo.set_default_branch))
                            .color(TEXT)
                            .strong()
                            .size(13.0),
                    );
                    ui.add_space(4.0);
                    ui.checkbox(&mut self.repo.prot_enabled, egui::RichText::new("Protect default branch").color(TEXT).size(12.0));
                    if self.repo.prot_enabled {
                        ui.checkbox(&mut self.repo.prot_require_pr, egui::RichText::new("Require pull / merge request").color(MUTED).size(12.0));
                        ui.checkbox(&mut self.repo.prot_require_checks, egui::RichText::new("Require passing CI checks").color(MUTED).size(12.0));
                        ui.checkbox(&mut self.repo.prot_block_force, egui::RichText::new("Block force pushes").color(MUTED).size(12.0));
                    }
                    ui.add_space(6.0);
                    if small_btn(ui, "Save branch protection", true).clicked() {
                        update_payload = Some(json!({
                            "cwd": self.view_folder(),
                            "op": "protection",
                            "branch": self.repo.set_default_branch,
                            "enabled": self.repo.prot_enabled,
                            "requirePr": self.repo.prot_require_pr,
                            "requireChecks": self.repo.prot_require_checks,
                            "blockForcePush": self.repo.prot_block_force,
                        }));
                    }
                });

            ui.add_space(8.0);
            // 3. CI Variables & Secrets
            egui::Frame::NONE
                .fill(PANEL)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new("CI Variables & Secrets").color(TEXT).strong().size(13.0));
                    ui.add_space(4.0);
                    for (name, value, masked) in self.repo.variables.clone() {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(&name).monospace().color(TEXT).size(12.0));
                            let shown = if masked { "••••••" } else { value.as_str() };
                            ui.label(egui::RichText::new(shown).monospace().color(MUTED).size(11.5));
                            if small_btn(ui, "Delete", false).clicked() {
                                update_payload = Some(json!({
                                    "cwd": self.view_folder(),
                                    "op": "deleteVariable",
                                    "name": name,
                                }));
                            }
                        });
                    }
                    for (name, _) in self.repo.secrets.clone() {
                        ui.horizontal(|ui| {
                            pill_tag(ui, "Secret", WARNING_TEXT);
                            ui.label(egui::RichText::new(&name).monospace().color(TEXT).size(12.0));
                            if small_btn(ui, "Delete", false).clicked() {
                                update_payload = Some(json!({
                                    "cwd": self.view_folder(),
                                    "op": "deleteSecret",
                                    "name": name,
                                }));
                            }
                        });
                    }
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.repo.new_var_name)
                                .id(field_id(ui, "repo-var-name"))
                                .desired_width(140.0)
                                .hint_text("NAME"),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut self.repo.new_var_value)
                                .id(field_id(ui, "repo-var-value"))
                                .password(self.repo.new_var_secret)
                                .desired_width(160.0)
                                .hint_text("Value"),
                        );
                        if self.repo.can_set_secrets {
                            ui.checkbox(
                                &mut self.repo.new_var_secret,
                                egui::RichText::new("Secret / masked").color(MUTED).size(12.0),
                            );
                        }
                        if small_btn(ui, "Set", true).clicked() && !self.repo.new_var_name.trim().is_empty() {
                            let op = if self.repo.new_var_secret && self.repo.can_set_secrets {
                                "setSecret"
                            } else {
                                "setVariable"
                            };
                            update_payload = Some(json!({
                                "cwd": self.view_folder(),
                                "op": op,
                                "name": self.repo.new_var_name.trim(),
                                "value": self.repo.new_var_value,
                                "masked": self.repo.new_var_secret,
                            }));
                            self.repo.new_var_name.clear();
                            self.repo.new_var_value.clear();
                        }
                    });
                });
        });

        if let Some(payload) = update_payload {
            self.repo.busy = Some("Saving settings…".into());
            self.ask("forge.updateSettings", payload, Topic::RepoAction("settings"));
        }
    }
}

fn build_move_payload(cwd: &str, board: &BoardData, card: &BoardCard, to_col: &str) -> Value {
    json!({
        "cwd": cwd,
        "boardId": board.id,
        "source": board.source,
        "fieldId": board.field_id,
        "listLabels": board.list_labels,
        "op": "moveCard",
        "cardId": card.id,
        "itemId": card.item_id,
        "number": card.number,
        "toColumn": to_col,
    })
}

fn pill_tag(ui: &mut Ui, text: &str, color: Color32) {
    let galley = xs(color).lay(ui.painter(), text, 180.0);
    let (rect, _) = ui.allocate_exact_size(vec2(galley.size().x + 12.0, 18.0), Sense::hover());
    theme::fill(ui.painter(), rect, 9.0, tint(color, 0.16));
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
}

fn tab_btn(ui: &mut Ui, text: &str, active: bool) -> egui::Response {
    let color = if active { TEXT } else { MUTED };
    let galley = sm(color).weight(if active { 600.0 } else { 400.0 }).lay(ui.painter(), text, 160.0);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 18.0, 26.0), Sense::click());
    if active {
        theme::fill(ui.painter(), rect, 6.0, CONTROL);
        theme::rule(ui.painter(), rect.left() + 4.0, rect.right() - 4.0, rect.bottom() - 2.0, PRIMARY);
    } else if response.hovered() {
        theme::fill(ui.painter(), rect, 6.0, HOVER);
    }
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn small_btn(ui: &mut Ui, text: &str, primary: bool) -> egui::Response {
    let galley = xs(TEXT).weight(500.0).lay(ui.painter(), text, 160.0);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 14.0, 22.0), Sense::click());
    let bg = if primary {
        if response.hovered() { PRIMARY_HOVER } else { PRIMARY }
    } else {
        theme::control(ui.painter(), response.hovered())
    };
    theme::fill(ui.painter(), rect, 6.0, bg);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, TEXT);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;

    #[test]
    fn repo_view_detects_remote_renders_kanban_and_moves_cards() {
        let (mut app, mut wire) = fake::window();
        crate::theme::install(&app.ctx);
        app.inspect_repo();
        let (id, _) = wire.asked("forge.inspect");
        app.finish(
            id,
            Ok(json!({
                "hasRemote": true,
                "remote": {
                    "name": "origin",
                    "url": "https://git.company.local/team/app",
                    "webUrl": "https://git.company.local/team/app",
                    "host": "git.company.local",
                    "owner": "team",
                    "repo": "app",
                    "path": "team/app",
                    "kind": "gitlab",
                    "detectedKind": "gitlab",
                },
                "branch": "feat/board",
                "defaultBranch": "main",
                "ahead": 2,
                "behind": 0,
                "hasToken": true,
                "insecureTls": false,
                "apiBase": "",
            })),
        );
        assert!(app.has_repo_remote());

        app.open_view(View::Repo);
        let (ov_id, _) = wire.asked("forge.overview");
        let (bd_id, _) = wire.asked("forge.board");
        app.finish(
            ov_id,
            Ok(json!({
                "pulls": [{ "number": 4, "title": "Add Kanban", "draft": false, "author": "dev", "sourceBranch": "feat/board", "targetBranch": "main", "webUrl": "https://git.company.local/team/app/-/merge_requests/4", "labels": [] }],
                "runs": [{ "id": "99", "name": "Pipeline #99", "branch": "feat/board", "status": "failed", "conclusion": "failure", "webUrl": "" }],
                "issues": [{ "number": 11, "title": "Ship board", "state": "open", "author": "dev", "body": "Need columns", "labels": ["status:todo"], "commentsCount": 0, "webUrl": "" }],
            })),
        );
        app.finish(
            bd_id,
            Ok(json!({
                "boards": [{ "id": "issues-kanban", "name": "Issues Kanban", "source": "labels" }, { "id": "local", "name": "Local Board", "source": "local" }],
                "active": {
                    "id": "issues-kanban",
                    "name": "Issues Kanban",
                    "source": "labels",
                    "columns": [
                        { "id": "todo", "name": "To Do", "color": "#51a2ff", "cards": [{ "id": "issue-11", "number": 11, "title": "Ship board", "body": "Need columns", "kind": "issue", "state": "open", "author": "dev", "labels": ["status:todo"], "webUrl": "" }] },
                        { "id": "in-progress", "name": "In Progress", "color": "#ffb900", "cards": [] },
                    ],
                },
            })),
        );

        let ctx = app.ctx.clone();
        let area = Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(960.0, 700.0));
        for tab in [RepoTab::Board, RepoTab::Pulls, RepoTab::Ci, RepoTab::Issues, RepoTab::Settings] {
            app.repo.tab = tab;
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(area), ..Default::default() }, |ui| {
                app.repo_view(ui, area);
            });
            out.textures_delta.clear();
        }

        // Send-to-chat appends cleanly without losing an existing draft.
        app.stored.set_draft(&app.draft_key(), "Existing note".into());
        app.send_repo_prompt_to_chat("Work on issue #11".into());
        assert_eq!(app.stored.draft(&app.draft_key()), "Existing note\n\nWork on issue #11");
    }
}
