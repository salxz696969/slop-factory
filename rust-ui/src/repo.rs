//! The Repo workplace beside the chat: Kanban / project boards, pull requests, CI runs & logs,
//! issues, and essential repo & self-hosted forge settings.

use crate::app::{App, Topic};
use crate::clock;
use crate::keyboard::field_id;
use crate::mascot::Scene;
use crate::motion;
use crate::reader::Hint;
use crate::theme::{self, Icon, icons, rgb, sm, tint, xs};
use crate::viewers::View;
use eframe::egui::{self, Color32, CornerRadius, Margin, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RepoTab {
    /// The files of the repository and its README, where GitHub opens a repository.
    #[default]
    Code,
    Board,
    Pulls,
    Ci,
    Issues,
    Settings,
}

impl RepoTab {
    /// In GitHub's order.
    const ALL: [(RepoTab, Icon, &str); 6] = [
        (RepoTab::Code, icons::CODE_XML, "Code"),
        (RepoTab::Issues, icons::CIRCLE_DOT, "Issues"),
        (RepoTab::Pulls, icons::GIT_PULL_REQUEST, "Pull requests"),
        (RepoTab::Ci, icons::CIRCLE_PLAY, "Actions"),
        (RepoTab::Board, icons::SQUARE_KANBAN, "Projects"),
        (RepoTab::Settings, icons::SETTINGS, "Settings"),
    ];
}

#[derive(Clone, Debug, Default)]
pub struct BoardMeta {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default)]
pub struct BoardCard {
    pub id: String,
    pub item_id: String,
    pub number: Option<u64>,
    pub title: String,
    pub body: String,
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
    pub created_at: String,
}

#[derive(Clone, Debug, Default)]
pub struct CiJob {
    pub id: String,
    pub name: String,
    pub stage: String,
    pub status: String,
    pub conclusion: String,
}

#[derive(Clone, Debug, Default)]
pub struct IssueItem {
    pub number: u64,
    pub title: String,
    pub author: String,
    pub body: String,
    pub labels: Vec<String>,
    pub comments_count: u64,
}

#[derive(Default)]
pub struct RepoState {
    pub folder: String,
    pub inspected: bool,
    pub has_remote: bool,
    pub remote_host: String,
    pub remote_path: String,
    pub remote_web_url: String,
    /// The address to clone, which the green Code button copies.
    pub remote_url: String,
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

    // Code: the folder that is open, from the top of the repository, and the README shown under it.
    pub code_path: String,
    /// The README that was asked for, and what it says, or why it could not be read.
    pub readme_path: Option<String>,
    pub readme: Option<Result<String, String>>,
    /// Where the open tab is in the band, for the orange line under it.
    pub active_tab_rect: Option<Rect>,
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
    /// Descriptions and comments laid out as markdown, by where they stand.
    pub markdown: std::collections::HashMap<String, crate::markdown::Document>,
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
        *self = RepoState { folder, tab: self.tab, ..RepoState::default() };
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
            self.remote_url = remote["url"].as_str().unwrap_or_default().to_owned();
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
            let color = parse_hex_color(col["color"].as_str().unwrap_or_default(), theme::info_text());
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

/// The colors of the Repo workplace, taken from the bars of the open project, as the rest of the window is:
/// panels a little of its color over the black, lines and the header of a panel a little more, and the main button
/// in the color of an open tab.
#[derive(Clone, Copy)]
struct Paint {
    panel: Color32,
    head: Color32,
    line: Color32,
    main: Color32,
    main_hover: Color32,
    control: Color32,
    control_hover: Color32,
    field: Color32,
    accent: Color32,
}

impl Paint {
    /// Without the color of a project.
    fn plain() -> Paint {
        Paint {
            // Clear, so that the picture behind the window shows through as in the rest of the panel.
            panel: tint(Color32::WHITE, if crate::look::is_dark() { 0.025 } else { 0.4 }),
            head: tint(theme::text(), if crate::look::is_dark() { 0.07 } else { 0.05 }),
            line: theme::border(),
            main: theme::primary(),
            main_hover: theme::primary_hover(),
            control: theme::control_rest(),
            control_hover: theme::control_hover(),
            field: tint(theme::text(), 0.05),
            accent: theme::primary(),
        }
    }
}

fn paint_id() -> egui::Id {
    egui::Id::unique("repo-paint")
}

/// The colors that `repo_view` set for this picture.
fn paint(ui: &Ui) -> Paint {
    ui.ctx().data(|data| data.get_temp(paint_id())).unwrap_or_else(Paint::plain)
}

/// What the forge calls a pull request, many and one, and its runs.
fn pull_words(kind: &str) -> (&'static str, &'static str) {
    if kind == "gitlab" { ("Merge requests", "Merge request") } else { ("Pull requests", "Pull request") }
}

/// What the forge calls the runs of its CI.
fn runs_word(kind: &str) -> &'static str {
    if kind == "gitlab" { "Pipelines" } else { "Actions" }
}

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "github" => "GitHub",
        "gitlab" => "GitLab",
        "gitea" => "Gitea",
        _ => "Git",
    }
}

fn status_visual(status: &str, conclusion: &str) -> (Icon, Color32, &'static str, bool) {
    match (status, conclusion) {
        (_, "success") | ("success", _) => (icons::CIRCLE_CHECK, theme::success(), "Passed", false),
        (_, "failure") | ("failed", _) | (_, "timed_out") => {
            (icons::CIRCLE_ALERT, theme::error_text(), "Failed", false)
        }
        (_, "cancelled") | ("cancelled", _) => (icons::CIRCLE_STOP, theme::muted(), "Cancelled", false),
        ("in_progress" | "running", _) => (icons::LOADER, theme::warning_text(), "Running", true),
        ("queued" | "pending", _) => (icons::CLOCK, theme::info_text(), "Queued", true),
        _ => (icons::CIRCLE_DASHED, theme::muted(), "Unknown", false),
    }
}

fn relative_time(raw: &str, now: i64) -> Option<String> {
    clock::parse(raw).map(|at| clock::ago_in_words(at, now))
}

impl App {
    /// Whether the active project has a Git remote URL.
    #[cfg(test)]
    pub fn has_repo_remote(&self) -> bool {
        let folder = self.repo_folder();
        !folder.is_empty() && self.repo.folder == folder && self.repo.inspected && self.repo.has_remote
    }

    /// Starts anew when another repository is shown. Answers about the one before would otherwise stand under its name.
    fn fit_repo(&mut self, folder: &str) {
        if self.repo.folder == folder {
            return;
        }
        self.repo.reset_for_folder(folder.to_owned());
        self.stop_topics(|topic| {
            matches!(
                topic,
                Topic::RepoOverview
                    | Topic::RepoBoard
                    | Topic::RepoPrDetail
                    | Topic::RepoCiJobs
                    | Topic::RepoCiLog
                    | Topic::RepoIssueDetail
                    | Topic::RepoReadme(_)
                    | Topic::RepoSettings
            )
        });
    }

    /// Inspects the active folder's Git remote (local git only, no network calls).
    pub fn inspect_repo(&mut self) {
        let folder = self.repo_folder();
        if folder.is_empty() || !self.connected {
            return;
        }
        self.fit_repo(&folder);
        self.ask("forge.inspect", json!({ "cwd": folder }), Topic::RepoInspect(folder));
    }

    /// Loads overview and Kanban board data when opening or refreshing the Repo panel.
    pub fn load_repo_view(&mut self) {
        self.load_repos();
        let folder = self.repo_folder();
        if folder.is_empty() || !self.connected {
            return;
        }
        self.fit_repo(&folder);
        self.repo.loading = true;
        self.repo.error = None;
        self.ask("forge.overview", json!({ "cwd": folder }), Topic::RepoOverview);
        self.load_repo_board(None);
        if self.repo.tab == RepoTab::Settings {
            self.load_repo_settings();
        }
    }

    pub fn load_repo_board(&mut self, board_id: Option<String>) {
        let folder = self.repo_folder();
        if folder.is_empty() || !self.connected {
            return;
        }
        let wanted = board_id.unwrap_or_else(|| self.repo.selected_board_id.clone());
        self.repo.board_loading = true;
        self.ask("forge.board", json!({ "cwd": folder, "boardId": wanted }), Topic::RepoBoard);
    }

    pub fn load_repo_settings(&mut self) {
        let folder = self.repo_folder();
        if folder.is_empty() || !self.connected {
            return;
        }
        self.repo.settings_loading = true;
        self.ask("forge.settings", json!({ "cwd": folder }), Topic::RepoSettings);
    }

    fn send_repo_prompt_to_chat(&mut self, prompt: String) {
        let key = self.draft_key();
        let existing = self.stored.draft(&key).trim().to_owned();
        let next = if existing.is_empty() { prompt } else { format!("{existing}\n\n{prompt}") };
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
                        created_at: r["createdAt"].as_str().unwrap_or_default().to_owned(),
                    })
                    .collect();
                self.repo.issues = v["issues"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|i| IssueItem {
                        number: i["number"].as_u64().unwrap_or(0),
                        title: i["title"].as_str().unwrap_or_default().to_owned(),
                        author: i["author"].as_str().unwrap_or_default().to_owned(),
                        body: i["body"].as_str().unwrap_or_default().to_owned(),
                        labels: i["labels"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|l| l.as_str().map(str::to_owned))
                            .collect(),
                        comments_count: i["commentsCount"].as_u64().unwrap_or(0),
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
                        let cwd = self.repo_folder();
                        self.ask("forge.prDetail", json!({ "cwd": cwd, "number": num }), Topic::RepoPrDetail);
                    }
                    self.load_repo_view();
                } else if refresh == "issue" {
                    self.repo.creating_issue = false;
                    self.repo.issue_comment.clear();
                    self.say("Issue updated.");
                    if let Some(num) = self.repo.selected_issue.as_ref().and_then(|i| i["number"].as_u64()) {
                        let cwd = self.repo_folder();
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
        if self.viewers.repos.is_none() && !self.has_git() {
            return crate::light::loading(ui, area, "Loading…");
        }
        if self.is_without_git() {
            return self.no_git_page(ui, area);
        }
        let area = self.repo_choice(ui, area);
        if let Some(why) = self.repo_problem() {
            crate::mascot::state(ui, area, Scene::Folder, "Git can’t read this repo", why);
            return;
        }
        let folder = self.repo_folder();
        if self.repo.folder != folder && !folder.is_empty() && self.connected {
            self.inspect_repo();
            self.load_repo_view();
        }
        let colors = Paint::plain();
        ui.ctx().data_mut(|data| data.insert_temp(paint_id(), colors));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
        child.set_clip_rect(area);
        child.spacing_mut().item_spacing = vec2(8.0, 8.0);
        // GitHub's page: the name of the repository and its tabs with a line under them.
        let has_remote = self.repo.has_remote || !self.repo.inspected;
        let top =
            egui::Frame::NONE.inner_margin(Margin { left: 16, right: 16, top: 14, bottom: 0 }).show(&mut child, |ui| {
                self.repo_header(ui);
                if has_remote {
                    self.repo_tab_bar(ui);
                } else {
                    ui.add_space(6.0);
                }
            });
        let bottom = top.response.rect.bottom();
        theme::rule(child.painter(), area.left(), area.right(), bottom, theme::edge());
        self.repo_tab_underline(&child, bottom);
        // In a place of its own, so that a row above that is too wide does not push this over the edge.
        let below = area.with_min_y(bottom + 8.0);
        let mut child = child.new_child(egui::UiBuilder::new().max_rect(below));
        egui::Frame::NONE.inner_margin(Margin { left: 16, right: 16, top: 8, bottom: 12 }).show(&mut child, |ui| {
            if !has_remote {
                self.repo_empty_notice(ui);
                return;
            }
            if self.repo.show_host_form || self.repo.auth_required {
                self.repo_host_form(ui);
            }
            if let Some(err) = self.repo.error.clone() {
                self.repo_banner(ui, icons::CIRCLE_ALERT, &err, theme::error_text(), false);
            }
            if let Some(busy) = self.repo.busy.clone() {
                self.repo_banner(ui, icons::LOADER, &busy, theme::info_text(), true);
            }
            match self.repo.tab {
                RepoTab::Code => self.repo_code_tab(ui),
                RepoTab::Board => self.repo_board_tab(ui),
                RepoTab::Pulls => self.repo_pulls_tab(ui),
                RepoTab::Ci => self.repo_ci_tab(ui),
                RepoTab::Issues => self.repo_issues_tab(ui),
                RepoTab::Settings => self.repo_settings_tab(ui),
            }
        });
    }

    fn repo_empty_notice(&self, ui: &mut Ui) {
        empty_state(
            ui,
            Scene::Folder,
            "Not online yet",
            "Add an origin remote, such as one on GitHub, to see issues, pull requests and builds here.",
            None,
        );
    }

    fn repo_banner(&self, ui: &mut Ui, icon: Icon, text: &str, color: Color32, spinning: bool) {
        egui::Frame::NONE
            .fill(tint(color, 0.09))
            .stroke(Stroke::new(1.0, tint(color, 0.28)))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(16, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    if spinning {
                        spin_ring(ui, 13.0, color);
                    } else {
                        draw_icon_inline(ui, icon, 14.0, color);
                    }
                    ui.add(egui::Label::new(egui::RichText::new(text).color(color).size(12.0)).wrap());
                });
            });
    }

    fn repo_header(&mut self, ui: &mut Ui) {
        let mut sync_op: Option<&'static str> = None;
        let mut refresh = false;
        let mut open_web = false;
        let mut toggle_auth = false;
        let compact = ui.available_width() < 640.0;

        let draw_identity = |ui: &mut Ui, repo: &RepoState| {
            // As GitHub: a book, "owner / name" with the name bold, and a round tag beside it.
            draw_icon_inline(ui, icons::BOOK_MARKED, 16.0, theme::muted());
            if let Some((owner, name)) = repo.remote_path.rsplit_once('/') {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.label(egui::RichText::new(owner).color(theme::text()).size(16.0));
                    ui.label(egui::RichText::new(" / ").color(theme::muted()).size(16.0));
                    ui.label(egui::RichText::new(name).color(theme::text()).strong().size(16.0));
                });
            } else {
                let title = if repo.remote_path.is_empty() { "Repository" } else { &repo.remote_path };
                ui.label(egui::RichText::new(title).color(theme::text()).strong().size(16.0));
            }
            pill_tag(ui, kind_label(&repo.remote_kind), theme::muted());
        };

        let draw_controls = |ui: &mut Ui,
                             repo: &RepoState,
                             sync_op: &mut Option<&'static str>,
                             refresh: &mut bool,
                             open_web: &mut bool,
                             toggle_auth: &mut bool| {
            // Segmented Git sync pill: Fetch | Pull | Push
            egui::Frame::NONE.show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if seg_btn(ui, Some(icons::ROTATE_CW), "Fetch", false).clicked() {
                        *sync_op = Some("fetch");
                    }
                    if seg_btn(ui, Some(icons::DOWNLOAD), "Pull", false).clicked() {
                        *sync_op = Some("pull");
                    }
                    if seg_btn(ui, Some(icons::ARROW_UP), "Push", false).clicked() {
                        *sync_op = Some("push");
                    }
                });
            });
            ui.add_space(4.0);
            if repo.loading {
                let (rect, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                spin_ring_at(ui, rect.center(), 6.5, theme::info_text());
                if resp.hint("Refreshing…").clicked() {
                    *refresh = true;
                }
            } else if ghost_icon_btn(ui, icons::REFRESH_CW, "Refresh", false).clicked() {
                *refresh = true;
            }
            let host_tip = if repo.has_token { "Host & token settings" } else { "Connect access token" };
            let host_lit = repo.show_host_form || (!repo.has_token && repo.has_remote);
            if ghost_icon_btn(ui, icons::SERVER, host_tip, host_lit).clicked() {
                *toggle_auth = true;
            }
            if !repo.remote_web_url.is_empty()
                && ghost_icon_btn(ui, icons::EXTERNAL_LINK, "Open in browser", false).clicked()
            {
                *open_web = true;
            }
        };

        if compact {
            ui.horizontal_wrapped(|ui| draw_identity(ui, &self.repo));
            ui.horizontal(|ui| {
                draw_controls(ui, &self.repo, &mut sync_op, &mut refresh, &mut open_web, &mut toggle_auth);
            });
        } else {
            ui.horizontal(|ui| {
                draw_identity(ui, &self.repo);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if !self.repo.remote_web_url.is_empty()
                        && ghost_icon_btn(ui, icons::EXTERNAL_LINK, "Open in browser", false).clicked()
                    {
                        open_web = true;
                    }
                    let host_tip = if self.repo.has_token { "Host & token settings" } else { "Connect access token" };
                    let host_lit = self.repo.show_host_form || (!self.repo.has_token && self.repo.has_remote);
                    if ghost_icon_btn(ui, icons::SERVER, host_tip, host_lit).clicked() {
                        toggle_auth = true;
                    }
                    if self.repo.loading {
                        let (rect, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                        spin_ring_at(ui, rect.center(), 6.5, theme::info_text());
                        if resp.hint("Refreshing…").clicked() {
                            refresh = true;
                        }
                    } else if ghost_icon_btn(ui, icons::REFRESH_CW, "Refresh", false).clicked() {
                        refresh = true;
                    }
                    ui.add_space(4.0);
                    egui::Frame::NONE.show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            if seg_btn(ui, Some(icons::ARROW_UP), "Push", false).clicked() {
                                sync_op = Some("push");
                            }
                            if seg_btn(ui, Some(icons::DOWNLOAD), "Pull", false).clicked() {
                                sync_op = Some("pull");
                            }
                            if seg_btn(ui, Some(icons::ROTATE_CW), "Fetch", false).clicked() {
                                sync_op = Some("fetch");
                            }
                        });
                    });
                });
            });
        }

        if let Some(op) = sync_op {
            let cwd = self.repo_folder();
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

        card_frame(ui, theme::code(), theme::border(), 12, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                draw_icon_inline(ui, icons::SERVER, 15.0, theme::info_text());
                ui.label(
                    egui::RichText::new(format!("Host connection — {}", self.repo.remote_host))
                        .color(theme::text())
                        .strong()
                        .size(13.0),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ghost_icon_btn(ui, icons::X, "Close", false).clicked() {
                        close = true;
                    }
                });
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Platform").color(theme::muted()).size(12.0));
                egui::Frame::NONE
                    .fill(paint(ui).field)
                    .stroke(Stroke::new(1.0, theme::edge()))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(2))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            for (id, label) in [
                                ("github", "GitHub"),
                                ("gitlab", "GitLab"),
                                ("gitea", "Gitea / Forgejo"),
                                ("plain", "Plain Git"),
                            ] {
                                let active = self.repo.host_kind_input == id;
                                if seg_btn(ui, None, label, active).clicked() {
                                    self.repo.host_kind_input = id.to_owned();
                                }
                            }
                        });
                    });
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Access token").color(theme::muted()).size(12.0));
                text_input(
                    ui,
                    "repo-host-token",
                    &mut self.repo.token_input,
                    if self.repo.has_token { "Saved (paste to replace)" } else { "Paste Personal Access Token" },
                    260.0,
                    true,
                );
                ui.label(egui::RichText::new("API URL").color(theme::muted()).size(12.0));
                text_input(
                    ui,
                    "repo-host-api",
                    &mut self.repo.api_base_input,
                    "Auto-detected from remote",
                    220.0,
                    false,
                );
            });
            check_box(
                ui,
                &mut self.repo.insecure_tls_input,
                "Allow self-signed HTTPS certificate (self-hosted LAN/corporate server)",
                theme::muted(),
            );
            ui.horizontal(|ui| {
                if action_btn(ui, Some(icons::SAVE), "Save host", true).clicked() {
                    save = true;
                }
                if self.repo.has_token && action_btn(ui, Some(icons::TRASH_2), "Clear token", false).clicked() {
                    clear = true;
                }
            });
        });

        if close {
            self.repo.show_host_form = false;
            self.repo.auth_required = false;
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
            self.ask("forge.saveHost", json!({ "host": host, "clearToken": true }), Topic::RepoAction("host"));
        }
    }

    fn repo_tab_bar(&mut self, ui: &mut Ui) {
        let mut next_tab = None;
        let mut active_rect = None;
        let tabs = RepoTab::ALL.map(|(tab, icon, label)| {
            let count = match tab {
                RepoTab::Pulls => self.repo.pulls.len(),
                RepoTab::Issues => self.repo.issues.len(),
                _ => 0,
            };
            let label = match tab {
                RepoTab::Pulls => pull_words(&self.repo.remote_kind).0,
                RepoTab::Ci => runs_word(&self.repo.remote_kind),
                _ => label,
            };
            (tab, icon, label, (count > 0).then_some(count))
        });
        let gaps = 4.0 * (tabs.len() - 1) as f32;
        let wide: f32 = tabs.iter().map(|(_, _, label, count)| nav_tab_width(ui, label, *count)).sum();
        // With little room only the open tab has its name.
        let named = wide + gaps <= ui.available_width();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (tab, icon, label, count) in tabs {
                let active = self.repo.tab == tab;
                let resp = nav_tab_btn(ui, icon, label, count, active, named || active);
                if active {
                    active_rect = Some(resp.rect);
                }
                if resp.clicked() {
                    next_tab = Some(tab);
                }
            }
        });
        // The line goes under the open tab once the band is drawn, in `repo_tab_underline`.
        if let Some(rect) = active_rect {
            self.repo.active_tab_rect = Some(rect);
        }
        if let Some(tab) = next_tab {
            self.repo.tab = tab;
            if tab == RepoTab::Code {
                self.repo.code_path.clear();
            }
            if tab == RepoTab::Board && self.repo.active_board.is_none() {
                self.load_repo_board(None);
            } else if tab == RepoTab::Settings && !self.repo.settings_loaded {
                self.load_repo_settings();
            }
        }
    }

    /// GitHub's orange line under the open tab, on the line under the band, gliding to the next tab.
    fn repo_tab_underline(&self, ui: &Ui, bottom: f32) {
        let Some(rect) = self.repo.active_tab_rect else { return };
        let id = ui.scope_id().with("repo-tab-bar");
        let left = motion::toward(ui.ctx(), id.with("l"), rect.left(), motion::FOLD);
        let right = motion::toward(ui.ctx(), id.with("r"), rect.right(), motion::FOLD);
        let bar = Rect::from_min_max(pos2(left, bottom - 2.0), pos2(right, bottom));
        theme::fill(ui.painter(), bar, 1.0, paint(ui).accent);
    }

    // -----------------------------------------------------------------------
    // Code: the files of the open folder and its README, as GitHub opens a repository
    // -----------------------------------------------------------------------

    fn repo_code_tab(&mut self, ui: &mut Ui) {
        let path = self.repo.code_path.clone();
        // Files are known by where they are in the open folder, and the repository may lie deeper in it.
        let repo = self.chosen_repo();
        let listed = [repo.as_str(), path.as_str()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>();
        let listed = listed.join("/");
        let inside = |path: &str| match path.strip_prefix(repo.as_str()) {
            Some(rest) if !repo.is_empty() => rest.trim_start_matches('/').to_owned(),
            _ => path.to_owned(),
        };
        if !self.viewers.folders.contains_key(&listed) {
            self.list_folder(&listed);
        }
        let mut go_to: Option<String> = None;
        let mut glance: Option<String> = None;
        let mut jump: Option<RepoTab> = None;
        let mut copy = false;
        let mut sync: Option<&'static str> = None;
        let name = self.repo.remote_path.rsplit('/').next().unwrap_or("repository").to_owned();

        // The line above the files: the branch, where the open folder is, and the green Code button.
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if !self.repo.branch.is_empty() {
                let words = format!("{}  ", self.repo.branch);
                branch_button(ui, &words).hint("The branch that is checked out");
            }
            if !path.is_empty() {
                ui.spacing_mut().item_spacing.x = 4.0;
                if link_words(ui, &name, 15.0, true).clicked() {
                    go_to = Some(String::new());
                }
                let mut so_far = String::new();
                let parts: Vec<&str> = path.split('/').collect();
                for (place, part) in parts.iter().enumerate() {
                    ui.label(egui::RichText::new("/").color(theme::muted()).size(15.0));
                    if !so_far.is_empty() {
                        so_far.push('/');
                    }
                    so_far.push_str(part);
                    if place + 1 == parts.len() {
                        ui.label(egui::RichText::new(*part).color(theme::text()).strong().size(15.0));
                    } else if link_words(ui, part, 15.0, false).clicked() {
                        go_to = Some(so_far.clone());
                    }
                }
            } else {
                if self.repo.behind > 0
                    && action_btn(ui, Some(icons::DOWNLOAD), &format!("Pull {}", self.repo.behind), false)
                        .hint("Bring in the commits that are on the remote")
                        .clicked()
                {
                    sync = Some("pull");
                }
                if self.repo.ahead > 0
                    && action_btn(ui, Some(icons::ARROW_UP), &format!("Push {}", self.repo.ahead), false)
                        .hint("Send your commits to the remote")
                        .clicked()
                {
                    sync = Some("push");
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !self.repo.remote_url.is_empty()
                    && action_btn(ui, Some(icons::CODE_XML), "Code", true)
                        .hint(format!("Copy {}", self.repo.remote_url))
                        .clicked()
                {
                    copy = true;
                }
            });
        });

        let entries: Option<Vec<(String, bool)>> =
            self.viewers.folders.get(&listed).and_then(|it| it.as_ref()).map(|it| {
                it.iter()
                    .filter(|entry| !entry.ignored)
                    .map(|entry| (entry.path.clone(), entry.folder))
                    .filter(|(path, _)| path.rsplit('/').next() != Some(".git"))
                    .collect()
            });
        let now = self.now;
        egui::ScrollArea::vertical().id_salt("repo-code").show(ui, |ui| {
            // Room for the scroll bar, which stands over what is beside it.
            ui.set_max_width(ui.available_width() - 18.0);
            gh_box(
                ui,
                |ui| {
                    // Where the latest commit stands on GitHub: here the state of the branch and of its last run.
                    if let Some(run) = self.repo.runs.first() {
                        let (icon, color, words, live) = status_visual(&run.status, &run.conclusion);
                        if live {
                            spin_ring(ui, 14.0, color);
                        } else {
                            draw_icon_inline(ui, icon, 14.0, color);
                        }
                        let response = link_words(ui, &run.name, 13.0, true).hint(words);
                        if response.clicked() {
                            jump = Some(RepoTab::Ci);
                        }
                        ui.label(
                            egui::RichText::new(format!("{} on {}", words.to_lowercase(), run.branch))
                                .color(theme::muted())
                                .size(12.5),
                        );
                    } else {
                        draw_icon_inline(ui, icons::GIT_COMMIT, 14.0, theme::muted());
                        ui.label(egui::RichText::new(&self.repo.branch).color(theme::text()).strong().size(13.0));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(when) = self.repo.runs.first().and_then(|run| relative_time(&run.created_at, now)) {
                            ui.label(egui::RichText::new(when).color(theme::muted()).size(12.0));
                        }
                        let sync_words = match (self.repo.ahead, self.repo.behind) {
                            (0, 0) => "Up to date".to_owned(),
                            (ahead, 0) => format!("{ahead} ahead"),
                            (0, behind) => format!("{behind} behind"),
                            (ahead, behind) => format!("{ahead} ahead, {behind} behind"),
                        };
                        ui.label(egui::RichText::new(sync_words).color(theme::muted()).size(12.0));
                        draw_icon_inline(ui, icons::GIT_BRANCH, 13.0, theme::muted());
                    });
                },
                |ui| match &entries {
                    None => loading_here(ui, "Loading the files…"),
                    Some(entries) if entries.is_empty() && path.is_empty() => {
                        egui::Frame::NONE.inner_margin(Margin::symmetric(16, 14)).show(ui, |ui| {
                            ui.label(egui::RichText::new("This repository is empty.").color(theme::muted()).size(13.0));
                        });
                    }
                    Some(entries) => {
                        let mut first = true;
                        if !path.is_empty() {
                            let row = file_row(ui, true, icons::FOLDER, "..");
                            if row.clicked() {
                                go_to = Some(path.rsplit_once('/').map(|(up, _)| up.to_owned()).unwrap_or_default());
                            }
                            first = false;
                        }
                        for (entry, folder) in entries {
                            let file_name = entry.rsplit('/').next().unwrap_or(entry);
                            let icon = if *folder { icons::FOLDER } else { icons::FILE };
                            if file_row(ui, first, icon, file_name).clicked() {
                                if *folder {
                                    go_to = Some(inside(entry));
                                } else {
                                    glance = Some(entry.clone());
                                }
                            }
                            first = false;
                        }
                    }
                },
            );

            // The README of the open folder under its files.
            let readme = entries.as_ref().and_then(|entries| {
                entries
                    .iter()
                    .filter(|(_, folder)| !folder)
                    .map(|(path, _)| path)
                    .find(|path| {
                        let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
                        name == "readme.md" || name == "readme" || name == "readme.txt"
                    })
                    .cloned()
            });
            if let Some(readme) = readme {
                if self.repo.readme_path.as_deref() != Some(readme.as_str()) {
                    self.repo.readme_path = Some(readme.clone());
                    self.repo.readme = None;
                    let payload = json!({ "cwd": self.view_folder(), "relativePath": readme });
                    self.ask("projects.readFile", payload, Topic::RepoReadme(readme.clone()));
                }
                let file_name = readme.rsplit('/').next().unwrap_or(&readme).to_owned();
                gh_box(
                    ui,
                    |ui| {
                        draw_icon_inline(ui, icons::BOOK_OPEN, 15.0, theme::muted());
                        ui.label(egui::RichText::new(&file_name).color(theme::text()).strong().size(13.0));
                    },
                    |ui| {
                        egui::Frame::NONE.inner_margin(Margin::symmetric(24, 18)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            match &self.repo.readme {
                                None => loading_here(ui, "Loading the README…"),
                                Some(Err(problem)) => {
                                    ui.label(egui::RichText::new(problem).color(theme::muted()).size(12.5));
                                }
                                Some(Ok(text)) => {
                                    let text = text.clone();
                                    markdown_body(&mut self.repo.markdown, ui, &format!("readme-{readme}"), &text);
                                }
                            }
                        });
                    },
                );
            }
        });

        if let Some(path) = go_to {
            self.repo.code_path = path;
        }
        if let Some(path) = glance {
            self.glance_at(path);
        }
        if let Some(tab) = jump {
            self.repo.tab = tab;
        }
        if copy {
            ui.ctx().copy_text(self.repo.remote_url.clone());
            self.say("Copied the clone address");
        }
        if let Some(op) = sync {
            let cwd = self.repo_folder();
            self.repo.busy = Some(format!("Running git {op}…"));
            self.ask("forge.fetch", json!({ "cwd": cwd, "op": op }), Topic::RepoAction("sync"));
        }
    }

    pub fn hear_repo_readme(&mut self, path: String, outcome: Result<Value, String>) {
        if self.repo.readme_path.as_deref() != Some(path.as_str()) {
            return;
        }
        self.repo.markdown.remove(&format!("readme-{path}"));
        self.repo.readme = Some(match outcome {
            Ok(answer) => match answer["contents"].as_str() {
                Some(text) if !text.contains('\0') => Ok(text.to_owned()),
                _ => Err("This README can't be shown.".into()),
            },
            Err(problem) => Err(problem),
        });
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

        // Board toolbar
        ui.horizontal(|ui| {
            if !self.repo.boards.is_empty() {
                egui::Frame::NONE
                    .fill(paint(ui).field)
                    .stroke(Stroke::new(1.0, theme::edge()))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(2))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            for meta in &self.repo.boards {
                                let active = self.repo.selected_board_id == meta.id;
                                if seg_btn(ui, None, &meta.name, active).clicked() && !active {
                                    switch_board = Some(meta.id.clone());
                                }
                            }
                        });
                    });
            }
            if self.repo.board_loading && self.repo.active_board.is_some() {
                spin_ring(ui, 13.0, theme::info_text());
                ui.label(egui::RichText::new("Syncing board…").color(theme::muted()).size(12.0));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.repo.active_board.as_ref().is_some_and(|b| b.source == "local")
                    && action_btn(ui, Some(icons::PLUS), "Column", self.repo.adding_column).clicked()
                {
                    self.repo.adding_column = !self.repo.adding_column;
                }
            });
        });

        if let Some(note) = self.repo.board_note.clone() {
            self.repo_banner(ui, icons::TRIANGLE_ALERT, &note, theme::warning_text(), false);
        }

        if self.repo.adding_column {
            ui.horizontal(|ui| {
                let enter = text_input_enter(
                    ui,
                    "repo-new-col",
                    &mut self.repo.new_column_name,
                    "New column name",
                    200.0,
                    false,
                );
                if (enter || action_btn(ui, Some(icons::PLUS), "Add", true).clicked())
                    && !self.repo.new_column_name.trim().is_empty()
                {
                    add_col_action = Some(json!({
                        "cwd": self.repo_folder(),
                        "boardId": "local",
                        "source": "local",
                        "op": "addColumn",
                        "name": self.repo.new_column_name.trim(),
                    }));
                    self.repo.new_column_name.clear();
                    self.repo.adding_column = false;
                }
                if action_btn(ui, None, "Cancel", false).clicked() {
                    self.repo.adding_column = false;
                }
            });
        }

        // Selected card detail preview bar
        if let Some((col_id, card)) = self.repo.selected_card.clone() {
            card_frame(ui, theme::popup_card(), theme::border(), 12, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    if let Some(n) = card.number {
                        ui.label(egui::RichText::new(format!("#{n}")).monospace().color(theme::muted()).size(12.5));
                    }
                    ui.label(egui::RichText::new(&card.title).color(theme::text()).strong().size(13.5));
                    if !card.author.is_empty() {
                        ui.label(egui::RichText::new(format!("@{}", card.author)).color(theme::muted()).size(11.5));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if ghost_icon_btn(ui, icons::X, "Close", false).clicked() {
                            self.repo.selected_card = None;
                        }
                        if self.repo.active_board.as_ref().is_some_and(|b| b.source == "local")
                            && ghost_icon_btn(ui, icons::TRASH_2, "Delete card", false).clicked()
                        {
                            delete_action = Some(json!({
                                "cwd": self.repo_folder(),
                                "boardId": "local",
                                "source": "local",
                                "op": "deleteCard",
                                "cardId": card.id,
                            }));
                            self.repo.selected_card = None;
                        }
                        if !card.web_url.is_empty()
                            && ghost_icon_btn(ui, icons::EXTERNAL_LINK, "Open in browser", false).clicked()
                        {
                            open_url = Some(card.web_url.clone());
                        }
                        let prefix = card.number.map(|n| format!("#{n} ")).unwrap_or_default();
                        if action_btn(ui, Some(icons::MESSAGE_SQUARE), "Send to chat", true).clicked() {
                            send_prompt = Some(format!("Work on board task {prefix}{}:\n{}", card.title, card.body));
                        }
                    });
                });
                if !card.body.trim().is_empty() {
                    ui.add(egui::Label::new(egui::RichText::new(&card.body).color(theme::muted()).size(12.0)).wrap());
                }
                if let Some(board) = self.repo.active_board.clone() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new("Move to").color(theme::muted()).size(11.5));
                        for col in &board.columns {
                            if col.id == col_id {
                                continue;
                            }
                            if dot_btn(ui, col.color, &col.name).clicked() {
                                move_action = Some(build_move_payload(&self.repo_folder(), &board, &card, &col.id));
                                self.repo.selected_card = Some((col.id.clone(), card.clone()));
                            }
                        }
                    });
                }
            });
        }

        let Some(board) = self.repo.active_board.clone() else {
            if self.repo.board_loading || self.repo.loading {
                loading_here(ui, "Loading the board…");
            } else {
                empty_state(
                    ui,
                    Scene::Sleep,
                    "No board yet",
                    "Refresh to look for the boards of this repository.",
                    None,
                );
            }
            return;
        };

        let col_count = board.columns.len();
        egui::ScrollArea::horizontal().id_salt("repo-kanban-horizontal").auto_shrink([false, false]).show(ui, |ui| {
            let max_col_height = (ui.available_height() - 16.0).max(200.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                for (idx, col) in board.columns.iter().enumerate() {
                    let has_cards = !col.cards.is_empty();
                    let adding = self.repo.adding_in_column.as_deref() == Some(&col.id);
                    // A column of GitHub's project boards: the darker ground with a gray line, its color only in the dot.
                    let _ = has_cards;
                    egui::Frame::NONE
                        .fill(paint(ui).panel)
                        .stroke(Stroke::new(1.0, theme::edge()))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(248.0);
                                ui.spacing_mut().item_spacing.y = 8.0;

                                // Column header: colored status dot + title + tinted count + add icon
                                ui.horizontal(|ui| {
                                    let (dot_rect, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
                                    ui.painter().circle_filled(dot_rect.center(), 4.0, col.color);
                                    ui.label(egui::RichText::new(&col.name).color(theme::text()).strong().size(13.0));
                                    tinted_count_chip(ui, col.cards.len(), col.color);
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ghost_icon_btn(ui, icons::PLUS, "Add card", adding).clicked() {
                                            if adding {
                                                self.repo.adding_in_column = None;
                                            } else {
                                                self.repo.adding_in_column = Some(col.id.clone());
                                                self.repo.new_card_title.clear();
                                                self.repo.new_card_body.clear();
                                            }
                                        }
                                    });
                                });

                                // Inline add card form (Enter submits, Escape cancels)
                                if adding {
                                    card_frame(ui, theme::popup_card(), tint(col.color, 0.45), 10, |ui| {
                                        ui.set_width(ui.available_width());
                                        let submitted = text_input_enter(
                                            ui,
                                            "repo-card-title",
                                            &mut self.repo.new_card_title,
                                            "Task title…",
                                            ui.available_width(),
                                            false,
                                        );
                                        multiline_input(
                                            ui,
                                            "repo-card-body",
                                            &mut self.repo.new_card_body,
                                            "Details (optional)",
                                            ui.available_width(),
                                            2,
                                        );
                                        ui.horizontal(|ui| {
                                            if (submitted || action_btn(ui, Some(icons::PLUS), "Add", true).clicked())
                                                && !self.repo.new_card_title.trim().is_empty()
                                            {
                                                create_action = Some(json!({
                                                    "cwd": self.repo_folder(),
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
                                            if action_btn(ui, None, "Cancel", false).clicked() {
                                                self.repo.adding_in_column = None;
                                            }
                                        });
                                    });
                                }

                                if !has_cards && !adding {
                                    if empty_column_placeholder(ui, col.color).clicked() {
                                        self.repo.adding_in_column = Some(col.id.clone());
                                        self.repo.new_card_title.clear();
                                        self.repo.new_card_body.clear();
                                    }
                                } else if has_cards {
                                    let list_max = (max_col_height - 56.0).max(140.0);
                                    egui::ScrollArea::vertical()
                                        .id_salt(("repo-kanban-col", &col.id))
                                        .max_height(list_max)
                                        .auto_shrink([false, true])
                                        .show(ui, |ui| {
                                            ui.set_width(248.0);
                                            ui.spacing_mut().item_spacing.y = 8.0;
                                            for card in &col.cards {
                                                let selected = self
                                                    .repo
                                                    .selected_card
                                                    .as_ref()
                                                    .is_some_and(|(_, c)| c.id == card.id);
                                                let stroke = if selected { theme::link() } else { theme::edge() };
                                                card_frame(ui, paint(ui).head, stroke, 10, |ui| {
                                                    ui.set_width(ui.available_width());
                                                    ui.spacing_mut().item_spacing.y = 5.0;
                                                    if card.number.is_some() || !card.author.is_empty() {
                                                        ui.horizontal(|ui| {
                                                            if let Some(n) = card.number {
                                                                ui.label(
                                                                    egui::RichText::new(format!("#{n}"))
                                                                        .monospace()
                                                                        .color(theme::muted())
                                                                        .size(11.0),
                                                                );
                                                            }
                                                            if !card.author.is_empty() {
                                                                ui.with_layout(
                                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                                    |ui| {
                                                                        ui.label(
                                                                            egui::RichText::new(format!(
                                                                                "@{}",
                                                                                card.author
                                                                            ))
                                                                            .color(theme::muted())
                                                                            .size(11.0),
                                                                        );
                                                                    },
                                                                );
                                                            }
                                                        });
                                                    }
                                                    let title_text = match card.number {
                                                        Some(n) => format!("#{n} {}", card.title),
                                                        None => card.title.clone(),
                                                    };
                                                    let title_resp = ui.add(
                                                        egui::Label::new(
                                                            egui::RichText::new(&card.title)
                                                                .color(theme::text())
                                                                .strong()
                                                                .size(12.5),
                                                        )
                                                        .wrap()
                                                        .sense(Sense::click()),
                                                    );
                                                    if title_resp
                                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                        .clicked()
                                                    {
                                                        self.repo.selected_card = Some((col.id.clone(), card.clone()));
                                                    }
                                                    if !card.labels.is_empty() {
                                                        ui.horizontal_wrapped(|ui| {
                                                            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                                                            for label in card.labels.iter().take(4) {
                                                                pill_tag(ui, label, theme::info_text());
                                                            }
                                                        });
                                                    }
                                                    ui.horizontal(|ui| {
                                                        ui.spacing_mut().item_spacing.x = 2.0;
                                                        if idx > 0
                                                            && ghost_icon_btn(ui, icons::ARROW_LEFT, "Move left", false)
                                                                .clicked()
                                                        {
                                                            move_action = Some(build_move_payload(
                                                                &self.repo_folder(),
                                                                &board,
                                                                card,
                                                                &board.columns[idx - 1].id,
                                                            ));
                                                        }
                                                        if idx + 1 < col_count
                                                            && ghost_icon_btn(
                                                                ui,
                                                                icons::ARROW_RIGHT,
                                                                "Move right",
                                                                false,
                                                            )
                                                            .clicked()
                                                        {
                                                            move_action = Some(build_move_payload(
                                                                &self.repo_folder(),
                                                                &board,
                                                                card,
                                                                &board.columns[idx + 1].id,
                                                            ));
                                                        }
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(egui::Align::Center),
                                                            |ui| {
                                                                if ghost_icon_btn(
                                                                    ui,
                                                                    icons::MESSAGE_SQUARE,
                                                                    "Send to chat",
                                                                    false,
                                                                )
                                                                .clicked()
                                                                {
                                                                    send_prompt = Some(format!(
                                                                        "Work on task {title_text}:\n{}",
                                                                        card.body
                                                                    ));
                                                                }
                                                            },
                                                        );
                                                    });
                                                });
                                            }
                                        });
                                }
                            });
                        });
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
        let mut jump_checks = false;
        let (many, one) = pull_words(&self.repo.remote_kind);

        ui.horizontal(|ui| {
            if self.repo.selected_pr.is_some() && action_btn(ui, Some(icons::ARROW_LEFT), many, false).clicked() {
                self.repo.selected_pr = None;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if action_btn(
                    ui,
                    Some(icons::GIT_PULL_REQUEST),
                    &format!("New {}", one.to_lowercase()),
                    !self.repo.creating_pr,
                )
                .clicked()
                {
                    self.repo.creating_pr = !self.repo.creating_pr;
                    if self.repo.creating_pr {
                        self.repo.new_pr_head = self.repo.branch.clone();
                        self.repo.new_pr_base = self.repo.default_branch.clone();
                    }
                }
            });
        });

        if self.repo.creating_pr {
            gh_box(
                ui,
                |ui| {
                    draw_icon_inline(ui, icons::GIT_PULL_REQUEST, 15.0, theme::success());
                    ui.label(egui::RichText::new("Open a pull request").color(theme::text()).strong().size(13.0));
                },
                |ui| {
                    egui::Frame::NONE.inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                        ui.horizontal_wrapped(|ui| {
                            draw_icon_inline(ui, icons::GIT_MERGE, 13.0, theme::muted());
                            ui.label(egui::RichText::new("base").color(theme::muted()).size(12.0));
                            text_input(ui, "repo-pr-base", &mut self.repo.new_pr_base, "main", 130.0, false);
                            draw_icon_inline(ui, icons::ARROW_LEFT, 13.0, theme::muted());
                            ui.label(egui::RichText::new("compare").color(theme::muted()).size(12.0));
                            text_input(ui, "repo-pr-head", &mut self.repo.new_pr_head, "branch", 150.0, false);
                        });
                        text_input(
                            ui,
                            "repo-pr-title",
                            &mut self.repo.new_pr_title,
                            "Title",
                            ui.available_width(),
                            false,
                        );
                        multiline_input(
                            ui,
                            "repo-pr-body",
                            &mut self.repo.new_pr_body,
                            "Add a description…",
                            ui.available_width(),
                            4,
                        );
                        ui.horizontal(|ui| {
                            check_box(ui, &mut self.repo.new_pr_draft, "Open as a draft", theme::muted());
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let words = if self.repo.new_pr_draft { "Create draft" } else { "Create pull request" };
                                if action_btn(ui, None, words, true).clicked()
                                    && !self.repo.new_pr_title.trim().is_empty()
                                {
                                    pr_action = Some(json!({
                                        "cwd": self.repo_folder(),
                                        "op": "create",
                                        "title": self.repo.new_pr_title.trim(),
                                        "body": self.repo.new_pr_body.trim(),
                                        "head": self.repo.new_pr_head.trim(),
                                        "base": self.repo.new_pr_base.trim(),
                                        "draft": self.repo.new_pr_draft,
                                    }));
                                }
                                if action_btn(ui, None, "Cancel", false).clicked() {
                                    self.repo.creating_pr = false;
                                }
                            });
                        });
                    });
                },
            );
        }

        if self.repo.pr_loading {
            loading_here(ui, "Loading the pull request…");
        } else if let Some(detail) = self.repo.selected_pr.clone() {
            let number = detail["number"].as_u64().unwrap_or(0);
            let branch = detail["sourceBranch"].as_str().unwrap_or_default().to_owned();
            let target = detail["targetBranch"].as_str().unwrap_or_default().to_owned();
            let author = detail["author"].as_str().unwrap_or_default().to_owned();
            let web = detail["webUrl"].as_str().unwrap_or_default().to_owned();
            let open = detail["state"].as_str().is_none_or(|state| state == "open");
            let (icon, color, state) = pull_state(detail["draft"] == true, detail["state"].as_str().unwrap_or("open"));
            let now = self.now;
            egui::ScrollArea::vertical().id_salt("repo-pr-detail").show(ui, |ui| {
                // Room for the scroll bar, which stands over what is beside it.
                ui.set_max_width(ui.available_width() - 18.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(detail["title"].as_str().unwrap_or_default()).color(theme::text()).size(24.0),
                    );
                    ui.label(egui::RichText::new(format!("#{number}")).color(theme::muted()).size(24.0));
                });
                ui.horizontal_wrapped(|ui| {
                    state_badge(ui, icon, state, color);
                    ui.label(egui::RichText::new(&author).color(theme::text()).strong().size(12.5));
                    let verb = if open { "wants to merge into" } else { "asked to merge into" };
                    ui.label(egui::RichText::new(verb).color(theme::muted()).size(12.5));
                    branch_chip(ui, &target);
                    ui.label(egui::RichText::new("from").color(theme::muted()).size(12.5));
                    branch_chip(ui, &branch);
                });
                // GitHub's tabs of a pull request. Its conversation is here; the checks and the changed files open
                // where the window shows them.
                ui.add_space(6.0);
                let tabs = ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let comments = detail["comments"].as_array().map_or(0, Vec::len);
                    let here = nav_tab_btn(ui, icons::MESSAGE_SQUARE, "Conversation", Some(comments), true, true);
                    if nav_tab_btn(ui, icons::CIRCLE_PLAY, "Checks", None, false, true).clicked() {
                        jump_checks = true;
                    }
                    if nav_tab_btn(ui, icons::FILE_DIFF, "Files changed", None, false, true).clicked() {
                        open_diff = true;
                    }
                    here.rect
                });
                let line = tabs.response.rect.bottom();
                theme::rule(ui.painter(), ui.min_rect().left(), ui.max_rect().right(), line, theme::edge());
                let under = Rect::from_min_max(pos2(tabs.inner.left(), line - 2.0), pos2(tabs.inner.right(), line));
                theme::fill(ui.painter(), under, 1.0, theme::primary());
                ui.add_space(16.0);
                let body = detail["body"].as_str().unwrap_or_default();
                comment_box(&mut self.repo.markdown, ui, &format!("pr-{number}"), &author, None, body);
                for (place, c) in detail["comments"].as_array().into_iter().flatten().enumerate() {
                    let when = relative_time(c["createdAt"].as_str().unwrap_or_default(), now);
                    comment_box(
                        &mut self.repo.markdown,
                        ui,
                        &format!("pr-{number}-{place}"),
                        c["author"].as_str().unwrap_or_default(),
                        when,
                        c["body"].as_str().unwrap_or_default(),
                    );
                }
                if open {
                    let mut checkout = false;
                    gh_box(
                        ui,
                        |ui| {
                            draw_icon_inline(ui, icons::GIT_MERGE, 15.0, color);
                            ui.label(egui::RichText::new("Merge").color(theme::text()).strong().size(13.0));
                            ui.label(egui::RichText::new(format!("{branch} into {target}")).color(theme::muted()).size(12.0));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                if !web.is_empty()
                                    && ghost_icon_btn(ui, icons::EXTERNAL_LINK, "Open in browser", false).clicked()
                                {
                                    open_url = Some(web.clone());
                                }
                                if ghost_icon_btn(ui, icons::FILE_DIFF, "Files changed", false).clicked() {
                                    open_diff = true;
                                }
                                if ghost_icon_btn(ui, icons::GIT_BRANCH, "Check out this branch", false).clicked() {
                                    checkout = true;
                                }
                            });
                        },
                        |ui| {
                            egui::Frame::NONE.inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    let merge = |method: &str| {
                                        Some(json!({ "cwd": self.repo_folder(), "op": "merge", "number": number, "method": method }))
                                    };
                                    if action_btn(ui, Some(icons::GIT_MERGE), "Squash and merge", true).clicked() {
                                        pr_action = merge("squash");
                                    }
                                    if action_btn(ui, None, "Merge commit", false).clicked() {
                                        pr_action = merge("merge");
                                    }
                                    if action_btn(ui, Some(icons::CHECK), "Approve", false).clicked() {
                                        pr_action =
                                            Some(json!({ "cwd": self.repo_folder(), "op": "approve", "number": number }));
                                    }
                                    if action_btn(ui, Some(icons::GIT_PULL_REQUEST_CLOSED), "Close", false).clicked() {
                                        pr_action =
                                            Some(json!({ "cwd": self.repo_folder(), "op": "close", "number": number }));
                                    }
                                });
                            });
                        },
                    );
                    if checkout {
                        pr_action = Some(json!({
                            "cwd": self.repo_folder(),
                            "op": "checkout",
                            "number": number,
                            "branch": branch,
                        }));
                    }
                    ui.add_space(4.0);
                }
                gh_box(
                    ui,
                    |ui| {
                        draw_icon_inline(ui, icons::MESSAGE_SQUARE, 14.0, theme::muted());
                        ui.label(egui::RichText::new("Add a comment").color(theme::text()).strong().size(12.5));
                    },
                    |ui| {
                        egui::Frame::NONE.inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            multiline_input(
                                ui,
                                "repo-pr-comment",
                                &mut self.repo.pr_comment,
                                "Leave a comment",
                                ui.available_width(),
                                3,
                            );
                            right_row(ui, |ui| {
                                if action_btn(ui, None, "Comment", true).clicked() && !self.repo.pr_comment.trim().is_empty() {
                                    pr_action = Some(json!({
                                        "cwd": self.repo_folder(),
                                        "op": "comment",
                                        "number": number,
                                        "body": self.repo.pr_comment.trim(),
                                    }));
                                }
                            });
                        });
                    },
                );
            });
        } else if self.repo.loading && self.repo.pulls.is_empty() {
            loading_here(ui, &format!("Loading {}…", many.to_lowercase()));
        } else {
            egui::ScrollArea::vertical().id_salt("repo-pr-list").show(ui, |ui| {
                // Room for the scroll bar, which stands over what is beside it.
                ui.set_max_width(ui.available_width() - 18.0);
                if self.repo.pulls.is_empty() {
                    if empty_state(
                        ui,
                        Scene::Sleep,
                        &format!("No open {}", many.to_lowercase()),
                        "Open one from your current branch, or refresh to check for new ones.",
                        Some("New pull request"),
                    ) {
                        self.repo.creating_pr = true;
                        self.repo.new_pr_head = self.repo.branch.clone();
                        self.repo.new_pr_base = self.repo.default_branch.clone();
                    }
                    return;
                }
                let count = self.repo.pulls.len();
                gh_box(
                    ui,
                    |ui| {
                        draw_icon_inline(ui, icons::GIT_PULL_REQUEST, 15.0, theme::text());
                        ui.label(egui::RichText::new(format!("{count} Open")).color(theme::text()).strong().size(12.5));
                    },
                    |ui| {
                        for (place, pr) in self.repo.pulls.iter().enumerate() {
                            let is_current = !self.repo.branch.is_empty() && pr.source_branch == self.repo.branch;
                            let (icon, color, _) = pull_state(pr.draft, "open");
                            let row = gh_row(ui, place == 0, false, |ui| {
                                ui.horizontal_top(|ui| {
                                    draw_icon_inline(ui, icon, 15.0, color);
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 4.0;
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                egui::RichText::new(&pr.title).color(theme::text()).strong().size(13.5),
                                            );
                                            for label in pr.labels.iter().take(4) {
                                                gh_label(ui, label);
                                            }
                                            if is_current {
                                                pill_tag(ui, "Your branch", theme::muted());
                                            }
                                        });
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            let by = if pr.draft { "draft by" } else { "opened by" };
                                            ui.label(
                                                egui::RichText::new(format!("#{} {by} {}", pr.number, pr.author))
                                                    .color(theme::muted())
                                                    .size(12.0),
                                            );
                                            ui.add_space(4.0);
                                            branch_chip(ui, &format!("{} → {}", pr.source_branch, pr.target_branch));
                                        });
                                    });
                                });
                            });
                            if row.clicked() {
                                open_pr = Some(pr.number);
                            }
                        }
                    },
                );
            });
        }

        if let Some(num) = open_pr {
            let cwd = self.repo_folder();
            self.repo.pr_loading = true;
            self.ask("forge.prDetail", json!({ "cwd": cwd, "number": num }), Topic::RepoPrDetail);
        }
        if let Some(payload) = pr_action {
            self.repo.busy = Some("Updating the pull request…".into());
            self.ask("forge.prAction", payload, Topic::RepoAction("pr"));
        }
        if open_diff {
            self.open_view(View::Changes);
        }
        if jump_checks {
            self.repo.tab = RepoTab::Ci;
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
        let mut collapse_jobs = false;
        let mut load_log: Option<(String, String)> = None;
        let mut ci_op: Option<(&'static str, String)> = None;
        let mut send_prompt: Option<String> = None;
        let mut open_url: Option<String> = None;
        let mut copy_log: Option<String> = None;
        let mut close_log = false;

        if let Some(err) = self.repo.ci_error.clone() {
            self.repo_banner(ui, icons::TRIANGLE_ALERT, &err, theme::warning_text(), false);
        }

        let now = self.now;
        let word = runs_word(&self.repo.remote_kind);
        if self.repo.loading && self.repo.runs.is_empty() {
            loading_here(ui, &format!("Loading {}…", word.to_lowercase()));
            return;
        }
        egui::ScrollArea::vertical().id_salt("repo-ci-scroll").show(ui, |ui| {
            // Room for the scroll bar, which stands over what is beside it.
            ui.set_max_width(ui.available_width() - 18.0);
            if self.repo.runs.is_empty() {
                empty_state(
                    ui,
                    Scene::Sleep,
                    "No workflow runs yet",
                    "Runs of workflows and pipelines of this repository show here.",
                    None,
                );
                return;
            }
            let count = self.repo.runs.len();
            gh_box(
                ui,
                |ui| {
                    draw_icon_inline(ui, icons::WORKFLOW, 15.0, theme::text());
                    let what = if word == "Pipelines" { "pipeline" } else { "workflow run" };
                    let runs = if count == 1 { format!("1 {what}") } else { format!("{count} {what}s") };
                    ui.label(egui::RichText::new(runs).color(theme::text()).strong().size(12.5));
                },
                |ui| {
                    for (place, run) in self.repo.runs.iter().enumerate() {
                        let selected = self.repo.selected_run_id.as_deref() == Some(&run.id);
                        let (icon, color, status_text, live) = status_visual(&run.status, &run.conclusion);
                        let row = gh_row(ui, place == 0, false, |ui| {
                            ui.horizontal_top(|ui| {
                                if live {
                                    spin_ring(ui, 15.0, color);
                                } else {
                                    draw_icon_inline(ui, icon, 15.0, color);
                                }
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 4.0;
                                    ui.label(egui::RichText::new(&run.name).color(theme::text()).strong().size(13.5));
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        ui.label(egui::RichText::new(status_text).color(color).size(12.0));
                                        if let Some(ago) = relative_time(&run.created_at, now) {
                                            ui.label(
                                                egui::RichText::new(format!("· {ago}"))
                                                    .color(theme::muted())
                                                    .size(12.0),
                                            );
                                        }
                                        if !run.branch.is_empty() {
                                            branch_chip(ui, &run.branch);
                                        }
                                    });
                                });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    let chevron = if selected { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT };
                                    draw_icon_inline(ui, chevron, 14.0, theme::muted());
                                    if !run.web_url.is_empty()
                                        && ghost_icon_btn(ui, icons::EXTERNAL_LINK, "Open run in browser", false)
                                            .clicked()
                                    {
                                        open_url = Some(run.web_url.clone());
                                    }
                                    if ghost_icon_btn(ui, icons::ROTATE_CW, "Re-run", false).clicked() {
                                        ci_op = Some(("rerun", run.id.clone()));
                                    }
                                });
                            });
                        });
                        if row.clicked() {
                            if selected {
                                collapse_jobs = true;
                            } else {
                                load_jobs = Some(run.id.clone());
                            }
                        }
                        if !selected {
                            continue;
                        }
                        // The jobs of the open run, each with its log right below it, as on GitHub's page of a run.
                        egui::Frame::NONE.inner_margin(Margin { left: 30, right: 10, top: 0, bottom: 10 }).show(
                            ui,
                            |ui| {
                                ui.set_width(ui.available_width());
                                ui.spacing_mut().item_spacing.y = 2.0;
                                if self.repo.ci_jobs_loading {
                                    crate::light::loading_band(ui, 36.0, "Loading jobs…");
                                    return;
                                }
                                if self.repo.ci_jobs.is_empty() {
                                    ui.label(
                                        egui::RichText::new("This run has no jobs to show.")
                                            .color(theme::muted())
                                            .size(12.0),
                                    );
                                    return;
                                }
                                for job in &self.repo.ci_jobs {
                                    let open = self.repo.selected_job_id.as_deref() == Some(&job.id);
                                    if job_row(ui, job, open).clicked() {
                                        if open {
                                            close_log = true;
                                        } else {
                                            load_log = Some((job.id.clone(), job.name.clone()));
                                        }
                                    }
                                    if !open {
                                        continue;
                                    }
                                    if self.repo.ci_log_loading {
                                        crate::light::loading_band(ui, 36.0, "Loading the log…");
                                    } else if let Some(log) = &self.repo.ci_log {
                                        match log_panel(ui, &job.id, log) {
                                            Some(LogAsk::Copy) => copy_log = Some(log.clone()),
                                            Some(LogAsk::Diagnose) => {
                                                let lines: Vec<&str> = log.lines().collect();
                                                let tail = lines[lines.len().saturating_sub(80)..].join("\n");
                                                send_prompt = Some(format!(
                                                    "Diagnose and fix this CI failure in job `{}`:\n```\n{tail}\n```",
                                                    job.name
                                                ));
                                            }
                                            None => {}
                                        }
                                    }
                                }
                            },
                        );
                    }
                },
            );
        });

        if close_log {
            self.repo.selected_job_id = None;
            self.repo.ci_log = None;
        }

        if collapse_jobs {
            self.repo.selected_run_id = None;
            self.repo.ci_jobs.clear();
        }
        if let Some(run_id) = load_jobs {
            let cwd = self.repo_folder();
            self.repo.selected_run_id = Some(run_id.clone());
            self.repo.ci_jobs.clear();
            self.repo.ci_jobs_loading = true;
            self.ask("forge.ciJobs", json!({ "cwd": cwd, "runId": run_id }), Topic::RepoCiJobs);
        }
        if let Some((job_id, name)) = load_log {
            let cwd = self.repo_folder();
            self.repo.selected_job_id = Some(job_id.clone());
            self.repo.selected_job_name = name;
            self.repo.ci_log_loading = true;
            self.ask("forge.ciLog", json!({ "cwd": cwd, "jobId": job_id }), Topic::RepoCiLog);
        }
        if let Some((op, run_id)) = ci_op {
            let cwd = self.repo_folder();
            self.repo.busy = Some("Triggering CI action…".into());
            self.ask("forge.ciAction", json!({ "cwd": cwd, "op": op, "runId": run_id }), Topic::RepoAction("ci"));
        }
        if let Some(text) = copy_log {
            ui.ctx().copy_text(text);
            self.say("Log copied to clipboard.");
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
            if self.repo.selected_issue.is_some() {
                if action_btn(ui, Some(icons::ARROW_LEFT), "Issues", false).clicked() {
                    self.repo.selected_issue = None;
                }
            } else {
                search_input(ui, "repo-issue-filter", &mut self.repo.issue_filter, "Filter issues", 240.0);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if action_btn(ui, Some(icons::CIRCLE_DOT), "New issue", !self.repo.creating_issue).clicked() {
                    self.repo.creating_issue = !self.repo.creating_issue;
                }
            });
        });

        if self.repo.creating_issue {
            gh_box(
                ui,
                |ui| {
                    draw_icon_inline(ui, icons::CIRCLE_DOT, 15.0, theme::success());
                    ui.label(egui::RichText::new("New issue").color(theme::text()).strong().size(13.0));
                },
                |ui| {
                    egui::Frame::NONE.inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                        text_input(
                            ui,
                            "repo-issue-title",
                            &mut self.repo.new_issue_title,
                            "Title",
                            ui.available_width(),
                            false,
                        );
                        multiline_input(
                            ui,
                            "repo-issue-body",
                            &mut self.repo.new_issue_body,
                            "Add a description…",
                            ui.available_width(),
                            4,
                        );
                        right_row(ui, |ui| {
                            if action_btn(ui, None, "Create issue", true).clicked()
                                && !self.repo.new_issue_title.trim().is_empty()
                            {
                                issue_action = Some(json!({
                                    "cwd": self.repo_folder(),
                                    "op": "create",
                                    "title": self.repo.new_issue_title.trim(),
                                    "body": self.repo.new_issue_body.trim(),
                                    "labels": [],
                                }));
                                self.repo.new_issue_title.clear();
                                self.repo.new_issue_body.clear();
                            }
                            if action_btn(ui, None, "Cancel", false).clicked() {
                                self.repo.creating_issue = false;
                            }
                        });
                    });
                },
            );
        }

        if self.repo.issue_loading {
            loading_here(ui, "Loading the issue…");
        } else if let Some(detail) = self.repo.selected_issue.clone() {
            let number = detail["number"].as_u64().unwrap_or(0);
            let title = detail["title"].as_str().unwrap_or_default().to_owned();
            let body = detail["body"].as_str().unwrap_or_default().to_owned();
            let author = detail["author"].as_str().unwrap_or_default().to_owned();
            let state = detail["state"].as_str().unwrap_or("open").to_owned();
            let web = detail["webUrl"].as_str().unwrap_or_default().to_owned();
            let (icon, color, state_word) = issue_state(&state);
            let comments: Vec<Value> = detail["comments"].as_array().cloned().unwrap_or_default();
            let now = self.now;
            egui::ScrollArea::vertical().id_salt("repo-issue-detail").show(ui, |ui| {
                // Room for the scroll bar, which stands over what is beside it.
                ui.set_max_width(ui.available_width() - 18.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(&title).color(theme::text()).size(24.0));
                    ui.label(egui::RichText::new(format!("#{number}")).color(theme::muted()).size(24.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if !web.is_empty()
                            && ghost_icon_btn(ui, icons::EXTERNAL_LINK, "Open in browser", false).clicked()
                        {
                            open_url = Some(web.clone());
                        }
                        if action_btn(ui, Some(icons::MESSAGE_SQUARE), "Send to chat", true).clicked() {
                            send_prompt = Some(format!("Work on issue #{number} ({title}):\n{body}"));
                        }
                    });
                });
                ui.horizontal_wrapped(|ui| {
                    state_badge(ui, icon, state_word, color);
                    if !author.is_empty() {
                        ui.label(egui::RichText::new(&author).color(theme::text()).strong().size(12.5));
                        ui.label(egui::RichText::new("opened this issue").color(theme::muted()).size(12.5));
                    }
                    let n = comments.len();
                    if n > 0 {
                        let words = if n == 1 { "· 1 comment".to_owned() } else { format!("· {n} comments") };
                        ui.label(egui::RichText::new(words).color(theme::muted()).size(12.5));
                    }
                    for label in detail["labels"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                        gh_label(ui, label);
                    }
                });
                let line = ui.cursor().top() + 4.0;
                theme::rule(ui.painter(), ui.min_rect().left(), ui.max_rect().right(), line, paint(ui).line);
                ui.add_space(14.0);
                comment_box(&mut self.repo.markdown, ui, &format!("issue-{number}"), &author, None, &body);
                for (place, c) in comments.iter().enumerate() {
                    let when = relative_time(c["createdAt"].as_str().unwrap_or_default(), now);
                    comment_box(
                        &mut self.repo.markdown,
                        ui,
                        &format!("issue-{number}-{place}"),
                        c["author"].as_str().unwrap_or_default(),
                        when,
                        c["body"].as_str().unwrap_or_default(),
                    );
                }
                gh_box(
                    ui,
                    |ui| {
                        draw_icon_inline(ui, icons::MESSAGE_SQUARE, 14.0, theme::muted());
                        ui.label(egui::RichText::new("Add a comment").color(theme::text()).strong().size(12.5));
                    },
                    |ui| {
                        egui::Frame::NONE.inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            multiline_input(
                                ui,
                                "repo-issue-comment",
                                &mut self.repo.issue_comment,
                                "Leave a comment",
                                ui.available_width(),
                                3,
                            );
                            right_row(ui, |ui| {
                                if action_btn(ui, None, "Comment", true).clicked()
                                    && !self.repo.issue_comment.trim().is_empty()
                                {
                                    issue_action = Some(json!({
                                        "cwd": self.repo_folder(),
                                        "op": "comment",
                                        "number": number,
                                        "body": self.repo.issue_comment.trim(),
                                    }));
                                }
                                let (toggle_op, toggle_icon, toggle_label) = if state == "open" {
                                    ("close", icons::CIRCLE_CHECK, "Close issue")
                                } else {
                                    ("reopen", icons::CIRCLE_DOT, "Reopen issue")
                                };
                                if action_btn(ui, Some(toggle_icon), toggle_label, false).clicked() {
                                    issue_action =
                                        Some(json!({ "cwd": self.repo_folder(), "op": toggle_op, "number": number }));
                                }
                            });
                        });
                    },
                );
            });
        } else if self.repo.loading && self.repo.issues.is_empty() {
            loading_here(ui, "Loading issues…");
        } else {
            let needle = self.repo.issue_filter.trim().to_ascii_lowercase();
            egui::ScrollArea::vertical().id_salt("repo-issue-list").show(ui, |ui| {
                // Room for the scroll bar, which stands over what is beside it.
                ui.set_max_width(ui.available_width() - 18.0);
                let shown: Vec<IssueItem> = self
                    .repo
                    .issues
                    .iter()
                    .filter(|i| needle.is_empty() || i.title.to_ascii_lowercase().contains(&needle))
                    .cloned()
                    .collect();
                if shown.is_empty() {
                    let (title, sub, cta) = if needle.is_empty() {
                        ("No open issues", "Create an issue to keep track of a bug or a task.", Some("New issue"))
                    } else {
                        ("No issues match", "Try other words in the filter.", None)
                    };
                    if empty_state(ui, Scene::Sleep, title, sub, cta) {
                        self.repo.creating_issue = true;
                    }
                    return;
                }
                let count = shown.len();
                gh_box(
                    ui,
                    |ui| {
                        draw_icon_inline(ui, icons::CIRCLE_DOT, 15.0, theme::text());
                        ui.label(egui::RichText::new(format!("{count} Open")).color(theme::text()).strong().size(12.5));
                    },
                    |ui| {
                        for (place, issue) in shown.iter().enumerate() {
                            let row = gh_row(ui, place == 0, false, |ui| {
                                ui.horizontal_top(|ui| {
                                    draw_icon_inline(ui, icons::CIRCLE_DOT, 15.0, theme::success());
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 4.0;
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                egui::RichText::new(&issue.title)
                                                    .color(theme::text())
                                                    .strong()
                                                    .size(13.5),
                                            );
                                            for label in issue.labels.iter().take(4) {
                                                gh_label(ui, label);
                                            }
                                        });
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "#{} opened by {}",
                                                issue.number, issue.author
                                            ))
                                            .color(theme::muted())
                                            .size(12.0),
                                        );
                                    });
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        if ghost_icon_btn(ui, icons::MESSAGE_SQUARE_PLUS, "Send to chat", false)
                                            .clicked()
                                        {
                                            send_prompt = Some(format!(
                                                "Work on issue #{} ({}):\n{}",
                                                issue.number, issue.title, issue.body
                                            ));
                                        }
                                        if issue.comments_count > 0 {
                                            ui.label(
                                                egui::RichText::new(issue.comments_count.to_string())
                                                    .color(theme::muted())
                                                    .size(12.0),
                                            );
                                            draw_icon_inline(ui, icons::MESSAGE_SQUARE, 13.0, theme::muted());
                                        }
                                    });
                                });
                            });
                            if row.clicked() && send_prompt.is_none() {
                                open_issue = Some(issue.number);
                            }
                        }
                    },
                );
            });
        }

        if let Some(num) = open_issue {
            let cwd = self.repo_folder();
            self.repo.issue_loading = true;
            self.ask("forge.issueDetail", json!({ "cwd": cwd, "number": num }), Topic::RepoIssueDetail);
        }
        if let Some(payload) = issue_action {
            self.repo.busy = Some("Updating the issue…".into());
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
            loading_here(ui, "Loading the settings…");
            return;
        }

        egui::ScrollArea::vertical().id_salt("repo-settings-scroll").show(ui, |ui| {
            let max_w = ui.available_width().min(720.0);
            ui.set_max_width(max_w);
            ui.spacing_mut().item_spacing.y = 12.0;

            // 1. General
            settings_section(
                ui,
                icons::SETTINGS,
                "General",
                "Repository metadata, visibility, and merge options.",
                |ui| {
                    ui.label(egui::RichText::new("Description").color(theme::muted()).size(11.5));
                    text_input(
                        ui,
                        "repo-set-desc",
                        &mut self.repo.set_description,
                        "Repository description",
                        ui.available_width(),
                        false,
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new("Default branch").color(theme::muted()).size(12.0));
                        text_input(ui, "repo-set-branch", &mut self.repo.set_default_branch, "main", 150.0, false);
                        ui.add_space(8.0);
                        check_box(ui, &mut self.repo.set_private, "Private repository", theme::text());
                    });
                    ui.horizontal_wrapped(|ui| {
                        check_box(ui, &mut self.repo.set_squash, "Squash merge", theme::muted());
                        check_box(ui, &mut self.repo.set_merge, "Merge commit", theme::muted());
                        check_box(ui, &mut self.repo.set_rebase, "Rebase merge", theme::muted());
                        check_box(ui, &mut self.repo.set_delete_branch, "Auto-delete head branch", theme::muted());
                    });
                    if action_btn(ui, Some(icons::SAVE), "Save general settings", true).clicked() {
                        update_payload = Some(json!({
                            "cwd": self.repo_folder(),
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
                },
            );

            // 2. Branch Protection
            settings_section(
                ui,
                icons::SHIELD_CHECK,
                &if self.repo.set_default_branch.is_empty() {
                    "Branch protection".to_owned()
                } else {
                    format!("Branch protection for {}", self.repo.set_default_branch)
                },
                "Safeguard your default branch from accidental pushes or unreviewed merges.",
                |ui| {
                    check_box(ui, &mut self.repo.prot_enabled, "Protect default branch", theme::text());
                    if self.repo.prot_enabled {
                        ui.indent("repo-prot-indent", |ui| {
                            check_box(
                                ui,
                                &mut self.repo.prot_require_pr,
                                "Require pull / merge request",
                                theme::muted(),
                            );
                            check_box(
                                ui,
                                &mut self.repo.prot_require_checks,
                                "Require passing CI checks",
                                theme::muted(),
                            );
                            check_box(ui, &mut self.repo.prot_block_force, "Block force pushes", theme::muted());
                        });
                    }
                    if action_btn(ui, Some(icons::SHIELD_CHECK), "Save branch protection", true).clicked() {
                        update_payload = Some(json!({
                            "cwd": self.repo_folder(),
                            "op": "protection",
                            "branch": self.repo.set_default_branch,
                            "enabled": self.repo.prot_enabled,
                            "requirePr": self.repo.prot_require_pr,
                            "requireChecks": self.repo.prot_require_checks,
                            "blockForcePush": self.repo.prot_block_force,
                        }));
                    }
                },
            );

            // 3. CI Variables & Secrets
            settings_section(
                ui,
                icons::LOCK,
                "CI Variables & Secrets",
                "Environment values exposed to Actions and CI pipelines.",
                |ui| {
                    if self.repo.variables.is_empty() && self.repo.secrets.is_empty() {
                        ui.label(
                            egui::RichText::new("No variables or secrets configured.").color(theme::muted()).size(12.0),
                        );
                    }
                    for (name, value, masked) in self.repo.variables.clone() {
                        egui::Frame::NONE
                            .fill(paint(ui).field)
                            .stroke(Stroke::new(1.0, theme::edge()))
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(&name).monospace().color(theme::text()).size(12.0));
                                    let shown = if masked { "••••••" } else { value.as_str() };
                                    ui.label(egui::RichText::new(shown).monospace().color(theme::muted()).size(11.5));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ghost_icon_btn(ui, icons::TRASH_2, "Delete variable", false).clicked() {
                                            update_payload = Some(json!({
                                                "cwd": self.repo_folder(),
                                                "op": "deleteVariable",
                                                "name": name,
                                            }));
                                        }
                                    });
                                });
                            });
                    }
                    for (name, _) in self.repo.secrets.clone() {
                        egui::Frame::NONE
                            .fill(paint(ui).field)
                            .stroke(Stroke::new(1.0, theme::edge()))
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    pill_tag(ui, "Secret", theme::warning_text());
                                    ui.label(egui::RichText::new(&name).monospace().color(theme::text()).size(12.0));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ghost_icon_btn(ui, icons::TRASH_2, "Delete secret", false).clicked() {
                                            update_payload = Some(json!({
                                                "cwd": self.repo_folder(),
                                                "op": "deleteSecret",
                                                "name": name,
                                            }));
                                        }
                                    });
                                });
                            });
                    }
                    ui.horizontal_wrapped(|ui| {
                        text_input(ui, "repo-var-name", &mut self.repo.new_var_name, "NAME", 150.0, false);
                        text_input(
                            ui,
                            "repo-var-value",
                            &mut self.repo.new_var_value,
                            "Value",
                            180.0,
                            self.repo.new_var_secret,
                        );
                        if self.repo.can_set_secrets {
                            check_box(ui, &mut self.repo.new_var_secret, "Secret", theme::muted());
                        }
                        if action_btn(ui, Some(icons::PLUS), "Set", true).clicked()
                            && !self.repo.new_var_name.trim().is_empty()
                        {
                            let op = if self.repo.new_var_secret && self.repo.can_set_secrets {
                                "setSecret"
                            } else {
                                "setVariable"
                            };
                            update_payload = Some(json!({
                                "cwd": self.repo_folder(),
                                "op": op,
                                "name": self.repo.new_var_name.trim(),
                                "value": self.repo.new_var_value,
                                "masked": self.repo.new_var_secret,
                            }));
                            self.repo.new_var_name.clear();
                            self.repo.new_var_value.clear();
                        }
                    });
                },
            );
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

// ---------------------------------------------------------------------------
// Motion-infused UI primitives matching Slop Factory's visual language
// ---------------------------------------------------------------------------

fn card_frame(ui: &mut Ui, fill: Color32, stroke: Color32, margin: i8, body: impl FnOnce(&mut Ui)) {
    egui::Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(margin))
        .show(ui, body);
}

fn settings_section(ui: &mut Ui, icon: Icon, title: &str, subtitle: &str, body: impl FnOnce(&mut Ui)) {
    gh_box(
        ui,
        |ui| {
            draw_icon_inline(ui, icon, 15.0, theme::muted());
            ui.label(egui::RichText::new(title).color(theme::text()).strong().size(13.0));
        },
        |ui| {
            egui::Frame::NONE.inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                ui.label(egui::RichText::new(subtitle).color(theme::muted()).size(12.0));
                body(ui);
            });
        },
    );
}

fn draw_icon_inline(ui: &mut Ui, icon: Icon, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size + 2.0), Sense::hover());
    icon.draw(ui.painter(), rect.center(), size, color);
}

fn spin_ring(ui: &mut Ui, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size + 2.0), Sense::hover());
    spin_ring_at(ui, rect.center(), size * 0.42, color);
}

fn spin_ring_at(ui: &Ui, center: Pos2, radius: f32, color: Color32) {
    let painter = ui.painter();
    painter.circle_stroke(center, radius, Stroke::new(1.8, tint(color, 0.2)));
    let angle = if motion::is_off() { 0.0 } else { (ui.ctx().input(|i| i.time) * 5.0) as f32 };
    let steps = 16;
    let arc: Vec<Pos2> = (0..=steps)
        .map(|s| angle + s as f32 / steps as f32 * std::f32::consts::TAU * 0.35)
        .map(|a| center + Vec2::angled(a) * radius)
        .collect();
    painter.line(arc, Stroke::new(1.8, color));
    if !motion::is_off() {
        ui.ctx().request_repaint();
    }
}

/// GitHub's button that names the branch: gray with a line, the branch icon, its name and an arrow.
fn branch_button(ui: &mut Ui, branch: &str) -> egui::Response {
    let galley = sm(theme::text()).weight(600.0).lay(ui.painter(), branch.trim(), 240.0);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 54.0, 32.0), Sense::hover());
    let hover = motion::lit(ui, &response, response.hovered());
    theme::fill(ui.painter(), rect, 6.0, motion::blend(theme::control_rest(), theme::control_hover(), hover));
    theme::outline(ui.painter(), rect, 6.0, theme::edge());
    icons::GIT_BRANCH.draw(ui.painter(), pos2(rect.left() + 17.0, rect.center().y), 14.0, theme::muted());
    ui.painter().galley(pos2(rect.left() + 30.0, rect.center().y - galley.size().y / 2.0), galley, theme::text());
    icons::CHEVRON_DOWN.draw(ui.painter(), pos2(rect.right() - 13.0, rect.center().y), 12.0, theme::muted());
    response
}

/// Words that open something, as GitHub's links: blue, or white when `strong`, and underlined under the mouse.
fn link_words(ui: &mut Ui, words: &str, size: f32, strong: bool) -> egui::Response {
    let color = if strong { theme::text() } else { theme::link() };
    let mut text = egui::RichText::new(words).color(color).size(size);
    if strong {
        text = text.strong();
    }
    let response = ui.add(egui::Label::new(text.clone()).sense(Sense::click()).selectable(false));
    if response.hovered() {
        let line = response.rect.bottom() - 1.0;
        ui.painter().hline(response.rect.x_range(), line, Stroke::new(1.0, theme::link()));
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A row of GitHub's file list: a folder or file icon and its name, blue and underlined under the mouse.
fn file_row(ui: &mut Ui, first: bool, icon: Icon, name: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
    let lit = motion::lit(ui, &response, response.hovered());
    if lit > 0.0 {
        ui.painter().rect_filled(rect.shrink(1.0), 0.0, tint(theme::hover(), lit));
    }
    if !first {
        theme::rule(ui.painter(), rect.left(), rect.right(), rect.top(), theme::edge());
    }
    let folder = icon == icons::FOLDER;
    icon.draw(
        ui.painter(),
        pos2(rect.left() + 24.0, rect.center().y),
        15.0,
        if folder { theme::link() } else { theme::muted() },
    );
    let color = if response.hovered() { theme::link() } else { theme::text() };
    let galley = sm(color).lay(ui.painter(), name, (rect.width() - 60.0).max(40.0));
    let at = pos2(rect.left() + 42.0, rect.center().y - galley.size().y / 2.0);
    if response.hovered() {
        let underline = egui::Rangef::new(at.x, at.x + galley.size().x);
        ui.painter().hline(underline, at.y + galley.size().y, Stroke::new(1.0, theme::link()));
    }
    ui.painter().galley(at, galley, color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn pill_tag(ui: &mut Ui, text: &str, color: Color32) {
    // As GitHub's "Public" beside the name of a repository: words in a thin round line.
    let galley = xs(color).weight(500.0).lay(ui.painter(), text, 180.0);
    let (rect, _) = ui.allocate_exact_size(vec2(galley.size().x + 14.0, 20.0), Sense::hover());
    theme::outline(ui.painter(), rect, 10.0, theme::edge());
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
}

fn tinted_count_chip(ui: &mut Ui, count: usize, color: Color32) {
    let text = count.to_string();
    let galley = xs(tint(theme::text(), 0.85)).weight(600.0).lay(ui.painter(), &text, 48.0);
    let (rect, _) = ui.allocate_exact_size(vec2((galley.size().x + 10.0).max(20.0), 18.0), Sense::hover());
    let _ = color;
    theme::fill(ui.painter(), rect, 9.0, theme::active());
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, tint(theme::text(), 0.85));
}

/// The name of a branch as GitHub writes it: blue, in code letters, on a little of its blue.
fn branch_chip(ui: &mut Ui, branch: &str) {
    let galley = xs(theme::link()).mono().lay(ui.painter(), branch, 240.0);
    let (rect, _) = ui.allocate_exact_size(vec2(galley.size().x + 12.0, 20.0), Sense::hover());
    theme::fill(ui.painter(), rect, 6.0, tint(theme::primary(), 0.16));
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, theme::link());
}

/// A tab of GitHub's line of tabs under the name of a repository: an icon, its word and a gray counter, a gray round
/// ground under the mouse, and the open one in white with an orange line under it (drawn by the bar).
fn nav_tab_btn(ui: &mut Ui, icon: Icon, name: &str, count: Option<usize>, active: bool, named: bool) -> egui::Response {
    let label = if named { name } else { "" };
    let label_g = sm(theme::text()).weight(if active { 600.0 } else { 400.0 }).lay(ui.painter(), label, 140.0);
    let count_g = count.map(|n| xs(theme::text()).weight(500.0).lay(ui.painter(), &n.to_string(), 40.0));
    let count_w = count_g.as_ref().map_or(0.0, |g| (g.size().x + 12.0).max(20.0) + 8.0);
    let width = 8.0 + 16.0 + 8.0 + label_g.size().x + count_w + 8.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, 40.0), Sense::click());
    let inner = Rect::from_center_size(rect.center(), vec2(rect.width(), 32.0));
    let hover = motion::lit(ui, &response, response.hovered());
    if hover > 0.0 {
        theme::fill(ui.painter(), inner, 6.0, tint(theme::hover(), hover));
    }
    let icon_color = if active { theme::text() } else { theme::muted() };
    icon.draw(ui.painter(), pos2(rect.left() + 16.0, rect.center().y), 15.0, icon_color);
    let text_x = rect.left() + 32.0;
    ui.painter().galley(pos2(text_x, rect.center().y - label_g.size().y / 2.0), label_g.clone(), theme::text());
    if let Some(cg) = count_g {
        let pill_w = (cg.size().x + 12.0).max(20.0);
        let pill = Rect::from_center_size(
            pos2(text_x + label_g.size().x + 8.0 + pill_w / 2.0, rect.center().y),
            vec2(pill_w, 18.0),
        );
        theme::fill(ui.painter(), pill, 9.0, theme::active());
        ui.painter().galley(pill.center() - cg.size() / 2.0, cg, theme::text());
    }
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, enabled, active, name));
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if named { response } else { response.hint(name) }
}

/// How wide such a tab is with its name, also when it is the open one.
fn nav_tab_width(ui: &Ui, name: &str, count: Option<usize>) -> f32 {
    let counter = count.map_or(0.0, |count| {
        let wide = xs(theme::text()).weight(500.0).lay(ui.painter(), &count.to_string(), 40.0).size().x;
        (wide + 12.0).max(20.0) + 8.0
    });
    40.0 + sm(theme::text()).weight(600.0).lay(ui.painter(), name, 140.0).size().x + counter
}

/// A button of a group of joined buttons, as GitHub's Fetch / Pull / Push would be. `active` is the chosen one.
fn seg_btn(ui: &mut Ui, icon: Option<Icon>, text: &str, active: bool) -> egui::Response {
    let galley = xs(theme::text()).weight(500.0).lay(ui.painter(), text, 140.0);
    let icon_w = if icon.is_some() { 18.0 } else { 0.0 };
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + icon_w + 20.0, 28.0), Sense::click());
    let hover = motion::lit(ui, &response, response.hovered());
    let fill =
        if active { theme::active() } else { motion::blend(theme::control_rest(), theme::control_hover(), hover) };
    theme::fill(ui.painter(), rect, 6.0, fill);
    theme::outline(ui.painter(), rect, 6.0, theme::edge());
    let mut x = rect.left() + 10.0;
    if let Some(icon) = icon {
        icon.draw(ui.painter(), pos2(x + 6.0, rect.center().y), 13.0, theme::muted());
        x += icon_w;
    }
    ui.painter().galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, theme::text());
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A button of GitHub: green for the main one, else gray, both with a thin line and round 6.
fn action_btn(ui: &mut Ui, icon: Option<Icon>, text: &str, primary: bool) -> egui::Response {
    let since = motion::mark(ui);
    let ink = if primary { theme::on_primary() } else { theme::text() };
    let galley = sm(ink).weight(500.0).lay(ui.painter(), text, 240.0);
    let icon_w = if icon.is_some() { 20.0 } else { 0.0 };
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + icon_w + 24.0, 32.0), Sense::click());
    let colors = paint(ui);
    let (fill, over, line) = if primary {
        (colors.main, colors.main_hover, tint(theme::text(), 0.10))
    } else {
        (colors.control, colors.control_hover, theme::edge())
    };
    theme::fill(ui.painter(), rect, 6.0, motion::near(ui, &response, fill, over));
    theme::outline(ui.painter(), rect, 6.0, line);
    let mut x = rect.left() + 12.0;
    if let Some(icon) = icon {
        let color = if primary { ink } else { theme::muted() };
        icon.draw(ui.painter(), pos2(x + 7.0, rect.center().y), 14.0, color);
        x += icon_w;
    }
    ui.painter().galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, ink);
    crate::keyboard::ring(ui.painter(), &response, 6.0);
    motion::press(ui, &response, since);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn dot_btn(ui: &mut Ui, dot: Color32, text: &str) -> egui::Response {
    let galley = xs(theme::text()).weight(500.0).lay(ui.painter(), text, 140.0);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 26.0, 24.0), Sense::click());
    let hover = motion::lit(ui, &response, response.hovered());
    theme::fill(ui.painter(), rect, 6.0, tint(dot, 0.08 + 0.10 * hover));
    theme::outline(ui.painter(), rect, 6.0, tint(dot, 0.25 + 0.25 * hover));
    ui.painter().circle_filled(pos2(rect.left() + 10.0, rect.center().y), 3.5, dot);
    ui.painter().galley(pos2(rect.left() + 18.0, rect.center().y - galley.size().y / 2.0), galley, theme::text());
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn ghost_icon_btn(ui: &mut Ui, icon: Icon, tip: &str, active: bool) -> egui::Response {
    let (rect, place) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
    if active {
        theme::fill(ui.painter(), rect, 6.0, theme::control_rest());
    }
    // Under the id of its own place, so that two buttons with the same words in one list do not share an id.
    let color = if active { theme::text() } else { theme::muted() };
    ui.push_id(place.id, |ui| crate::bar::icon_button(ui, rect, tip, icon, 14.0, color)).inner
}

fn empty_column_placeholder(ui: &mut Ui, color: Color32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
    let hover = motion::lit(ui, &response, response.hovered());
    theme::dashed(ui.painter(), rect, 8.0, tint(color, 0.22 + 0.28 * hover));
    if hover > 0.0 {
        theme::fill(ui.painter(), rect, 8.0, tint(color, 0.07 * hover));
    }
    let fg = motion::blend(theme::muted(), theme::text(), hover);
    let label = xs(fg).weight(500.0).lay(ui.painter(), "Add task", 120.0);
    let total_w = 14.0 + 4.0 + label.size().x;
    let start_x = rect.center().x - total_w / 2.0;
    icons::PLUS.draw(ui.painter(), pos2(start_x + 7.0, rect.center().y), 13.0, fg);
    ui.painter().galley(pos2(start_x + 18.0, rect.center().y - label.size().y / 2.0), label, fg);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn empty_state(ui: &mut Ui, of: Scene, title: &str, subtitle: &str, cta: Option<&str>) -> bool {
    ui.add_space(12.0);
    crate::mascot::state_band(ui, 280.0, of, title, subtitle);
    let Some(label) = cta else { return false };
    ui.add_space(8.0);
    ui.vertical_centered(|ui| action_btn(ui, Some(icons::PLUS), label, true).clicked()).inner
}

fn search_input(ui: &mut Ui, id_name: &str, value: &mut String, hint: &str, width: f32) {
    let id = field_id(ui, id_name);
    let focused = ui.memory(|m| m.has_focus(id));
    let stroke = if focused { Stroke::new(1.0, theme::primary()) } else { Stroke::new(1.0, theme::edge()) };
    egui::Frame::NONE
        .fill(paint(ui).field)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                draw_icon_inline(ui, icons::SEARCH, 13.0, theme::muted());
                ui.add(
                    egui::TextEdit::singleline(value)
                        .id(id)
                        .frame(egui::Frame::NONE)
                        .margin(Margin::ZERO)
                        .desired_width((width - 36.0).max(60.0))
                        .hint_text(egui::RichText::new(hint).color(theme::muted()).size(12.0))
                        .font(xs(theme::text()).format().font_id),
                );
            });
        });
}

fn text_input(ui: &mut Ui, id_name: &str, value: &mut String, hint: &str, width: f32, password: bool) {
    let _ = text_input_enter(ui, id_name, value, hint, width, password);
}

fn text_input_enter(ui: &mut Ui, id_name: &str, value: &mut String, hint: &str, width: f32, password: bool) -> bool {
    let id = field_id(ui, id_name);
    let focused = ui.memory(|m| m.has_focus(id));
    let stroke = if focused { Stroke::new(1.0, theme::primary()) } else { Stroke::new(1.0, theme::edge()) };
    let mut submitted = false;
    egui::Frame::NONE
        .fill(paint(ui).field)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            let resp = ui.add(
                egui::TextEdit::singleline(value)
                    .id(id)
                    .password(password)
                    .frame(egui::Frame::NONE)
                    .margin(Margin::ZERO)
                    .desired_width((width - 16.0).max(40.0))
                    .hint_text(egui::RichText::new(hint).color(theme::muted()).size(12.0))
                    .font(xs(theme::text()).format().font_id),
            );
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                submitted = true;
            }
        });
    submitted
}

fn multiline_input(ui: &mut Ui, id_name: &str, value: &mut String, hint: &str, width: f32, rows: usize) {
    let id = field_id(ui, id_name);
    let focused = ui.memory(|m| m.has_focus(id));
    let stroke = if focused { Stroke::new(1.0, theme::primary()) } else { Stroke::new(1.0, theme::edge()) };
    egui::Frame::NONE
        .fill(paint(ui).field)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(value)
                    .id(id)
                    .frame(egui::Frame::NONE)
                    .margin(Margin::ZERO)
                    .desired_rows(rows)
                    .desired_width((width - 16.0).max(60.0))
                    .hint_text(egui::RichText::new(hint).color(theme::muted()).size(12.0))
                    .font(xs(theme::text()).format().font_id),
            );
        });
}

fn check_box(ui: &mut Ui, checked: &mut bool, label: &str, color: Color32) {
    let galley = xs(color).lay(ui.painter(), label, 400.0);
    let size = vec2(16.0 + 6.0 + galley.size().x, galley.size().y.max(18.0));
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *checked = !*checked;
    }
    let hover = motion::lit(ui, &response, response.hovered());
    let box_rect = Rect::from_center_size(Pos2::new(rect.left() + 8.0, rect.center().y), vec2(15.0, 15.0));
    let colors = paint(ui);
    let fill = if *checked { colors.main } else { colors.field };
    let stroke = if *checked { colors.main } else { motion::blend(theme::edge(), theme::muted(), hover) };
    theme::fill(ui.painter(), box_rect, 4.0, fill);
    theme::outline(ui.painter(), box_rect, 4.0, stroke);
    if *checked {
        icons::CHECK.draw(ui.painter(), box_rect.center(), 11.0, theme::text());
    }
    ui.painter().galley(pos2(rect.left() + 22.0, rect.center().y - galley.size().y / 2.0), galley, color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand);
}

// ---------------------------------------------------------------------------
// GitHub's shapes in the colors and type of the window: a box of rows with a header, labels, counters, the state
// of a pull request or issue, and comments in a box with the name of their author on top.
// ---------------------------------------------------------------------------

/// A box with a thin line around it and rows inside, as GitHub lists pull requests. `header` stands on a lighter
/// gray above the rows.
fn gh_box(ui: &mut Ui, header: impl FnOnce(&mut Ui), body: impl FnOnce(&mut Ui)) {
    let colors = paint(ui);
    let boxed = egui::Frame::NONE
        .fill(colors.panel)
        .stroke(Stroke::new(1.0, Color32::TRANSPARENT))
        .corner_radius(CornerRadius::same(6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            let head = egui::Frame::NONE
                .fill(colors.head)
                .corner_radius(CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 })
                .inner_margin(Margin::symmetric(16, 12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                    ui.horizontal(header);
                });
            let rect = head.response.rect;
            theme::rule(ui.painter(), rect.left(), rect.right(), rect.bottom(), theme::edge());
            body(ui);
        });
    theme::outline(ui.painter(), boxed.response.rect, 6.0, theme::edge());
    ui.add_space(8.0);
}

fn gh_row(ui: &mut Ui, first: bool, selected: bool, body: impl FnOnce(&mut Ui)) -> egui::Response {
    let backdrop = ui.painter().add(egui::Shape::Noop);
    let inner = ui.scope_builder(egui::UiBuilder::new().sense(Sense::click()), |ui| {
        egui::Frame::NONE.inner_margin(Margin::symmetric(16, 11)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
            body(ui);
        });
    });
    let response = inner.response;
    let rect = response.rect;
    let lit = motion::lit(ui, &response, response.contains_pointer());
    let fill = if selected { paint(ui).head } else { tint(theme::hover(), lit) };
    ui.painter().set(backdrop, egui::Shape::rect_filled(rect.shrink(1.0), 0.0, fill));
    if !first {
        theme::rule(ui.painter(), rect.left(), rect.right(), rect.top(), theme::edge());
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The color GitHub would give a label, here picked from its name among the colors of projects.
fn label_color(name: &str) -> Color32 {
    let sum = name.bytes().fold(0u32, |sum, byte| sum.wrapping_mul(31).wrapping_add(u32::from(byte)));
    theme::PROJECT_COLORS[sum as usize % theme::PROJECT_COLORS.len()].1
}

/// A label as GitHub draws it: a pill in its own color with readable words.
fn gh_label(ui: &mut Ui, name: &str) {
    let color = label_color(name);
    let words = theme::readable(color, theme::canvas().blend(tint(color, 0.18)), theme::FOR_WORDS);
    let galley = xs(words).weight(500.0).lay(ui.painter(), name, 200.0);
    let (rect, _) = ui.allocate_exact_size(vec2(galley.size().x + 14.0, 20.0), Sense::hover());
    theme::fill(ui.painter(), rect, 10.0, tint(color, 0.18));
    theme::outline(ui.painter(), rect, 10.0, tint(color, 0.40));
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, words);
}

/// The state of a pull request or issue on its page, as GitHub's "Open" badge.
fn state_badge(ui: &mut Ui, icon: Icon, text: &str, color: Color32) {
    // Solid, as GitHub's: the dark green, purple, red or gray of the state with white words.
    let fill = theme::mix(color, 0.62, rgb(0x000000));
    let ink = Color32::WHITE;
    let galley = sm(ink).weight(600.0).lay(ui.painter(), text, 160.0);
    let (rect, _) = ui.allocate_exact_size(vec2(galley.size().x + 40.0, 32.0), Sense::hover());
    theme::fill(ui.painter(), rect, 16.0, fill);
    icon.draw(ui.painter(), pos2(rect.left() + 17.0, rect.center().y), 15.0, ink);
    ui.painter().galley(pos2(rect.left() + 29.0, rect.center().y - galley.size().y / 2.0), galley, ink);
}

fn pull_state(draft: bool, state: &str) -> (Icon, Color32, &'static str) {
    match state {
        "merged" => (icons::GIT_MERGE, theme::link_mail(), "Merged"),
        "closed" => (icons::GIT_PULL_REQUEST_CLOSED, theme::error_text(), "Closed"),
        _ if draft => (icons::GIT_PULL_REQUEST_DRAFT, theme::muted(), "Draft"),
        _ => (icons::GIT_PULL_REQUEST, theme::success(), "Open"),
    }
}

/// The icon, color and word of an issue.
fn issue_state(state: &str) -> (Icon, Color32, &'static str) {
    if state == "open" {
        (icons::CIRCLE_DOT, theme::success(), "Open")
    } else {
        (icons::CIRCLE_CHECK, theme::link_mail(), "Closed")
    }
}

/// A round mark with the first letter of a name, in a color picked from it, where GitHub shows a picture.
fn avatar(ui: &mut Ui, name: &str, size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let color = label_color(name);
    ui.painter().circle_filled(rect.center(), size / 2.0, theme::mix(color, 0.35, theme::canvas()));
    ui.painter().circle_stroke(rect.center(), size / 2.0 - 0.5, Stroke::new(1.0, tint(color, 0.5)));
    let letter: String = name.chars().next().map(|it| it.to_uppercase().collect()).unwrap_or_default();
    let galley = xs(theme::text()).weight(600.0).lay(ui.painter(), &letter, size);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, theme::text());
}

/// Markdown as the chat draws it, kept laid out between pictures under `key`.
fn markdown_body(
    docs: &mut std::collections::HashMap<String, crate::markdown::Document>,
    ui: &mut Ui,
    key: &str,
    text: &str,
) {
    let width = ui.available_width();
    let doc = docs.entry(key.to_owned()).or_default();
    doc.update(ui.painter(), text, width);
    let (rect, _) = ui.allocate_exact_size(vec2(width, doc.height), Sense::hover());
    doc.show(ui, rect.min, ui.scope_id().with(("repo-markdown", key)));
}

/// A comment as on GitHub: the round mark of its author beside a box whose top says who wrote it and when.
fn comment_box(
    docs: &mut std::collections::HashMap<String, crate::markdown::Document>,
    ui: &mut Ui,
    key: &str,
    author: &str,
    when: Option<String>,
    body: &str,
) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        avatar(ui, author, 28.0);
        ui.vertical(|ui| {
            gh_box(
                ui,
                |ui| {
                    ui.label(egui::RichText::new(author).color(theme::text()).strong().size(12.5));
                    let words = when.map_or_else(|| "commented".to_owned(), |when| format!("commented {when}"));
                    ui.label(egui::RichText::new(words).color(theme::muted()).size(12.0));
                },
                |ui| {
                    egui::Frame::NONE.inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if body.trim().is_empty() {
                            ui.label(
                                egui::RichText::new("No description provided.")
                                    .color(theme::muted())
                                    .italics()
                                    .size(12.5),
                            );
                        } else {
                            markdown_body(docs, ui, key, body);
                        }
                    });
                },
            );
        });
    });
}

/// What the buttons of a log ask for.
enum LogAsk {
    Copy,
    Diagnose,
}

/// A job of an open run: an arrow that turns when its log is open, its state, name and stage.
fn job_row(ui: &mut Ui, job: &CiJob, open: bool) -> egui::Response {
    let (icon, color, words, live) = status_visual(&job.status, &job.conclusion);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    let lit = motion::lit(ui, &response, response.hovered());
    theme::fill(ui.painter(), rect, 8.0, if open { paint(ui).head } else { tint(theme::hover(), lit) });
    let middle = rect.center().y;
    let turned = motion::shows(ui.ctx(), response.id.with("turned"), open, motion::FOLD);
    let arrow = if turned > 0.5 { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT };
    arrow.draw(ui.painter(), pos2(rect.left() + 14.0, middle), 12.0, theme::muted());
    let at = pos2(rect.left() + 34.0, middle);
    if live {
        spin_ring_at(ui, at, 5.5, color);
    } else {
        icon.draw(ui.painter(), at, 13.5, color);
    }
    let name = sm(theme::text()).weight(500.0).lay(ui.painter(), &job.name, (rect.width() - 200.0).max(40.0));
    let name_w = name.size().x;
    ui.painter().galley(pos2(rect.left() + 48.0, middle - name.size().y / 2.0), name, theme::text());
    if !job.stage.is_empty() {
        let stage = xs(theme::muted()).lay(ui.painter(), &job.stage, 160.0);
        ui.painter().galley(pos2(rect.left() + 56.0 + name_w, middle - stage.size().y / 2.0), stage, theme::muted());
    }
    let state = xs(theme::muted()).lay(ui.painter(), words, 120.0);
    ui.painter().galley(
        pos2(rect.right() - 12.0 - state.size().x, middle - state.size().y / 2.0),
        state,
        theme::muted(),
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The log of a job under its row, dark as code, with a few quiet buttons over its top right corner.
fn log_panel(ui: &mut Ui, id: &str, log: &str) -> Option<LogAsk> {
    let mut ask = None;
    egui::Frame::NONE
        .fill(theme::code())
        .stroke(Stroke::new(1.0, theme::border()))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin { left: 14, right: 6, top: 6, bottom: 10 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let lines = log.lines().count();
                let words = if lines == 1 { "1 line".to_owned() } else { format!("{lines} lines") };
                ui.label(egui::RichText::new(words).color(theme::muted()).size(11.5));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if ghost_icon_btn(ui, icons::MESSAGE_SQUARE_PLUS, "Diagnose in chat", false).clicked() {
                        ask = Some(LogAsk::Diagnose);
                    }
                    if ghost_icon_btn(ui, icons::COPY, "Copy the log", false).clicked() {
                        ask = Some(LogAsk::Copy);
                    }
                });
            });
            egui::ScrollArea::vertical().id_salt(("repo-ci-log", id)).max_height(360.0).stick_to_bottom(true).show(
                ui,
                |ui| {
                    ui.set_width(ui.available_width() - 8.0);
                    ui.add(
                        egui::Label::new(egui::RichText::new(log).monospace().color(theme::muted()).size(11.5))
                            .wrap()
                            .selectable(true),
                    );
                },
            );
        });
    ui.add_space(4.0);
    ask
}

/// A line of buttons at the right end, as high as a button.
fn right_row(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    let size = vec2(ui.available_width(), 28.0);
    ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), body);
}

/// What stands where a list or a page is while it loads, in the look of the whole window.
fn loading_here(ui: &mut Ui, words: &str) {
    crate::light::loading_band(ui, 240.0, words);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;

    /// A window with a GitLab remote, one board, a pull request, a pipeline and an issue.
    fn filled() -> (App, fake::Wire) {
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
                "runs": [{ "id": "99", "name": "Pipeline #99", "branch": "feat/board", "status": "failed", "conclusion": "failure", "webUrl": "", "createdAt": "2026-12-29T10:00:00Z" }],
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

        (app, wire)
    }

    #[test]
    fn repo_view_detects_remote_renders_kanban_and_moves_cards() {
        let (mut app, _wire) = filled();
        assert!(app.has_repo_remote());
        let ctx = app.ctx.clone();
        let area = Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(960.0, 700.0));
        for tab in [RepoTab::Code, RepoTab::Board, RepoTab::Pulls, RepoTab::Ci, RepoTab::Issues, RepoTab::Settings] {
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

    /// Pictures of every tab of the Repo workplace beside the chat: `SHOTS=folder cargo test repo_shots -- --ignored`,
    /// with `MODE=light` in the light look.
    #[test]
    #[ignore = "makes pictures to look at"]
    fn repo_shots() {
        let (mut app, mut wire) = filled();
        if std::env::var("MODE").is_ok_and(|mode| mode == "light") {
            app.stored.look.mode = crate::look::Mode::Light;
            crate::look::choose(app.stored.look.clone());
        }
        let ctx = app.ctx.clone();
        let mut camera = crate::shots::Camera::default();
        app.repo.tab = RepoTab::Code;
        let _ = camera.take(&ctx, vec2(1400.0, 900.0), 1.0, 2, |ui| app.window(ui));
        let (id, _) = wire.asked("projects.listEntries");
        app.finish(
            id,
            Ok(json!({ "entries": [
                { "path": "src", "kind": "directory" },
                { "path": "docs", "kind": "directory" },
                { "path": "target", "kind": "directory", "ignored": true },
                { "path": "Cargo.toml", "kind": "file" },
                { "path": "README.md", "kind": "file" },
                { "path": "LICENSE", "kind": "file" },
            ] })),
        );
        let _ = camera.take(&ctx, vec2(1400.0, 900.0), 1.0, 2, |ui| app.window(ui));
        let (id, _) = wire.asked("projects.readFile");
        app.finish(
            id,
            Ok(json!({ "contents": "# app\n\nA team board for **issues** and merge requests.\n\n## Build\n\n```\ncargo run\n```\n\n- Board with columns\n- Pipelines with logs\n" })),
        );
        let picture = camera.take(&ctx, vec2(1400.0, 900.0), 1.0, 12, |ui| app.window(ui));
        crate::shots::save(&picture, "repo-code");
        for (tab, name) in [
            (RepoTab::Board, "board"),
            (RepoTab::Pulls, "pulls"),
            (RepoTab::Ci, "ci"),
            (RepoTab::Issues, "issues"),
            (RepoTab::Settings, "settings"),
        ] {
            app.repo.tab = tab;
            let picture = camera.take(&ctx, vec2(1400.0, 900.0), 1.0, 12, |ui| app.window(ui));
            crate::shots::save(&picture, &format!("repo-{name}"));
        }
        let mut shot = |app: &mut App, name: &str| {
            let picture = camera.take(&ctx, vec2(1400.0, 900.0), 1.0, 12, |ui| app.window(ui));
            crate::shots::save(&picture, &format!("repo-{name}"));
        };
        app.repo.tab = RepoTab::Pulls;
        app.repo.pr_loading = true;
        shot(&mut app, "pull-loading");
        app.hear_repo_pr_detail(Ok(json!({
            "number": 4, "title": "Add Kanban", "state": "open", "draft": false, "author": "dev",
            "sourceBranch": "feat/board", "targetBranch": "main", "webUrl": "https://example.com/4",
            "body": "Adds a **board** with columns.\n\n- To Do\n- In Progress\n- Done",
            "comments": [{ "author": "sam", "body": "Looks good, one nit in `board.rs`.", "createdAt": "2026-12-29T09:00:00Z" }],
        })));
        shot(&mut app, "pull");
        app.repo.tab = RepoTab::Issues;
        app.hear_repo_issue_detail(Ok(json!({
            "number": 11, "title": "Ship board", "state": "open", "author": "dev", "body": "Need columns",
            "labels": ["status:todo", "ui"], "comments": [], "webUrl": "",
        })));
        shot(&mut app, "issue");
        app.repo.tab = RepoTab::Ci;
        app.repo.selected_run_id = Some("99".into());
        app.hear_repo_ci_jobs(Ok(json!({ "jobs": [
            { "id": "1", "name": "test", "stage": "build", "status": "completed", "conclusion": "success" },
            { "id": "2", "name": "lint", "stage": "build", "status": "completed", "conclusion": "failure" },
        ] })));
        app.repo.selected_job_id = Some("2".into());
        app.repo.selected_job_name = "lint".into();
        app.hear_repo_ci_log(Ok(json!({ "log": "error: unused variable `x`\n --> src/main.rs:3:9" })));
        shot(&mut app, "ci-jobs");
        app.repo.loading = true;
        app.repo.pulls.clear();
        app.repo.tab = RepoTab::Pulls;
        app.repo.selected_pr = None;
        shot(&mut app, "pulls-loading");
    }
}
