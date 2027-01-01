//! Folders with several repositories: which one Changes and Repo show, and what the agent of a chat edited, which needs
//! no Git at all.

use crate::app::{App, Topic};
use crate::branches::{Compare, chooser};
use crate::theme::{self, xs};
use crate::title_menu;
use crate::viewers::View;
use eframe::egui::{self, Rect, Ui};
use serde_json::{Value, json};

/// What the person chose to see in Changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    /// The repository of the folder. Without one, what this chat edited, or else all that lie in it.
    #[default]
    Usual,
    Chat,
    All,
    /// The repository that is chosen.
    One,
}

/// A repository in the open folder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Repository {
    /// Its folder as seen from the open one, which is itself empty here.
    pub path: String,
    pub branch: String,
    pub files: u64,
    pub added: u64,
    pub removed: u64,
    /// Why Git cannot read it: "moved", or something else. Empty when it can.
    pub problem: String,
}

fn read(answer: &Value) -> Vec<Repository> {
    let number = |value: &Value| value.as_u64().unwrap_or(0);
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let found = answer["repositories"].as_array().into_iter().flatten();
    let mut all: Vec<_> = found
        .map(|one| Repository {
            path: text(&one["path"]),
            branch: text(&one["branch"]),
            files: number(&one["files"]),
            added: number(&one["additions"]),
            removed: number(&one["deletions"]),
            problem: text(&one["problem"]),
        })
        .collect();
    // Those with changes come first and broken ones last. Otherwise they stay in the order of their names.
    all.sort_by_key(|one| (!one.problem.is_empty(), one.files == 0));
    all
}

fn last(path: &str) -> &str {
    path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(path)
}

impl App {
    /// The repositories below the open folder.
    fn nested(&self) -> impl Iterator<Item = &Repository> {
        self.viewers.repos.iter().flatten().filter(|one| !one.path.is_empty())
    }

    /// How many edits of files this chat has on the screen.
    fn edits_here(&self) -> usize {
        let edited = |item: &&crate::model::Item| item.kind == "file_change" && item.status == "completed";
        self.conversation.items.iter().filter(edited).count()
    }

    pub fn scope(&self) -> Scope {
        match self.viewers.scope {
            Scope::Usual if self.has_git() => Scope::One,
            Scope::Usual if self.edits_here() > 0 || (self.viewers.repos.is_some() && self.nested().count() == 0) => {
                Scope::Chat
            }
            Scope::Usual => Scope::All,
            chosen => chosen,
        }
    }

    /// The chosen repository as seen from the open folder. Empty is the folder itself.
    pub fn chosen_repo(&self) -> String {
        match &self.viewers.repo {
            Some(path) => path.clone(),
            None if self.has_git() => String::new(),
            None => self.nested().next().map(|one| one.path.clone()).unwrap_or_default(),
        }
    }

    /// The folder that Changes compares and that Repo shows.
    pub fn repo_folder(&self) -> String {
        let (folder, repo) = (self.view_folder(), self.chosen_repo());
        if repo.is_empty() || folder.is_empty() { folder } else { format!("{}/{repo}", folder.trim_end_matches('/')) }
    }

    /// Whether Changes and Repo have nothing at all to show here.
    pub fn is_without_git(&self) -> bool {
        !self.has_git() && self.viewers.repos.is_some() && self.nested().count() == 0
    }

    pub fn load_repos(&mut self) {
        let folder = self.view_folder();
        if !folder.is_empty() && self.connected {
            self.ask("review.getRepositories", json!({ "cwd": folder }), Topic::Repositories(folder.clone()));
        }
    }

    pub fn hear_repos(&mut self, folder: &str, outcome: Result<Value, String>) {
        if folder == self.view_folder() {
            self.viewers.repos = Some(read(&outcome.unwrap_or_default()));
            self.settle_repo();
        }
    }

    /// A folder without a repository of its own starts with the first below it, and stays there when another changes.
    pub fn settle_repo(&mut self) {
        if !self.has_git() && self.viewers.repo.is_none() {
            let first = self.nested().next().map(|one| one.path.clone());
            self.viewers.repo = first;
        }
    }

    /// Asks for what the chat edited or for the changes of all repositories. Gives false when only one is looked at.
    pub fn load_scope(&mut self) -> bool {
        let (scope, folder) = (self.scope(), self.view_folder());
        self.viewers.asked_scope = (scope, self.edits_here());
        let (method, payload) = match scope {
            Scope::Chat => ("review.getThreadEdits", json!({ "threadId": self.open, "cwd": folder })),
            Scope::All => {
                let payload = json!({ "cwd": folder, "diffs": true, "ignoreWhitespace": !self.viewers.whitespace });
                ("review.getRepositories", payload)
            }
            _ => return false,
        };
        self.asked_changes += 1;
        self.viewers.asked_changes = self.asked_changes;
        self.ask(method, payload, Topic::Changes(self.viewers.asked_changes));
        true
    }

    /// The changes in an answer about a chat or about all repositories.
    pub fn take_scope(&mut self, answer: &Value) -> Vec<crate::diff::File> {
        let name = if answer["edits"].is_array() { "edits" } else { "repositories" };
        if name == "repositories" {
            self.viewers.repos = Some(read(answer));
            self.settle_repo();
        }
        let parts = answer[name].as_array().into_iter().flatten();
        parts.flat_map(|part| crate::diff::read(part["diff"].as_str().unwrap_or_default())).collect()
    }

    /// Looks again when the chat edited more, or when it became known what there is to show.
    pub fn follow_scope(&mut self) {
        let (scope, edits) = self.viewers.asked_scope;
        let now = self.scope();
        if !self.connected || (now == scope && (now != Scope::Chat || edits == self.edits_here())) {
            return;
        }
        if now != scope {
            self.viewers.changes = None;
        }
        self.load_changes();
    }

    fn choose_scope(&mut self, scope: Scope, repo: Option<String>) {
        self.viewers.scope = scope;
        if let Some(repo) = repo.filter(|repo| *repo != self.chosen_repo()) {
            (self.viewers.repo, self.viewers.base) = (Some(repo), None);
            (self.viewers.compare, self.viewers.compared_with) = (Compare::Branch, None);
            self.viewers.commits.clear();
        }
        self.viewers.changes = None;
        self.load_changes();
        if self.viewers.tabs.contains(&View::Repo) {
            self.inspect_repo();
            self.load_repo_view();
        }
    }

    /// Chooses between this chat, all repositories and one of them. Gives where the next button goes. A folder that is
    /// one repository has nothing to choose from.
    pub fn scope_choice(&mut self, ui: &mut Ui, left: f32, top: f32) -> f32 {
        let scope = self.scope();
        let several = self.nested().count() > 0;
        if !several && scope == Scope::One {
            return left;
        }
        let name = match scope {
            Scope::Chat => "This chat".to_owned(),
            Scope::All => "All repos".to_owned(),
            _ => self.repo_name(&self.chosen_repo()),
        };
        let look = xs(theme::text()).weight(600.0);
        if !several && !self.has_git() {
            look.at(ui.painter(), egui::pos2(left + 8.0, top + 4.0), &name);
            return left;
        }
        let (response, right) = chooser(ui, left, top, look, &name, "which repository", 150.0);
        egui::Popup::menu(&response).frame(title_menu::frame()).gap(4.0).show(|ui| {
            ui.set_width(250.0);
            let mut chosen = None;
            if self.open.is_some() && title_menu::option(ui, "This chat", "", scope == Scope::Chat).clicked() {
                chosen = Some((Scope::Chat, None));
            }
            if several && title_menu::option(ui, "All repos", "", scope == Scope::All).clicked() {
                chosen = Some((Scope::All, None));
            }
            title_menu::divider(ui);
            let current = (scope == Scope::One).then(|| self.chosen_repo());
            if let Some(repo) = self.repo_list(ui, current.as_deref()) {
                chosen = Some((Scope::One, Some(repo)));
            }
            if let Some((scope, repo)) = chosen {
                ui.close();
                self.choose_scope(scope, repo);
            }
        });
        right + 4.0
    }

    /// The button above Repo in a folder with several. Gives the area below it.
    pub fn repo_choice(&mut self, ui: &mut Ui, area: Rect) -> Rect {
        if self.nested().count() == 0 {
            return area;
        }
        let current = self.chosen_repo();
        let look = xs(theme::text()).weight(600.0);
        let name = self.repo_name(&current);
        let (response, _) = chooser(ui, area.left() + 8.0, area.top() + 1.5, look, &name, "which repo", 200.0);
        egui::Popup::menu(&response).frame(title_menu::frame()).gap(4.0).show(|ui| {
            ui.set_width(250.0);
            if let Some(repo) = self.repo_list(ui, Some(&current)) {
                ui.close();
                self.choose_scope(Scope::One, Some(repo));
            }
        });
        area.with_min_y(area.top() + 34.0)
    }

    /// What Changes and Repo say about a chosen repository that Git cannot read.
    pub fn repo_problem(&self) -> Option<&'static str> {
        let chosen = self.chosen_repo();
        let one = self.viewers.repos.iter().flatten().find(|one| one.path == chosen && !one.problem.is_empty())?;
        Some(match one.problem.as_str() {
            "moved" => "It or its main repo was moved. “git worktree repair” in the main repo connects them again.",
            _ => "Its Git data is damaged.",
        })
    }

    fn repo_name(&self, path: &str) -> String {
        last(if path.is_empty() { &self.viewers.folder } else { path }).to_owned()
    }

    /// One line for each repository with how much changed in it. Gives the one that was clicked.
    fn repo_list(&self, ui: &mut Ui, current: Option<&str>) -> Option<String> {
        let mut chosen = None;
        let known = self.viewers.repos.as_deref().unwrap_or_default();
        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            let mut line = |ui: &mut Ui, one: &Repository| {
                let changed = match (one.files, one.added + one.removed) {
                    _ if !one.problem.is_empty() => "not readable".to_owned(),
                    (0, _) => one.branch.clone(),
                    (1, 0) => "1 file".to_owned(),
                    (files, 0) => format!("{files} files"),
                    _ => format!("+{} −{}", one.added, one.removed),
                };
                let name = if one.path.is_empty() { self.repo_name("") } else { one.path.clone() };
                if title_menu::option(ui, &name, &changed, current == Some(&*one.path)).clicked() {
                    chosen = Some(one.path.clone());
                }
            };
            if self.has_git() && !known.iter().any(|one| one.path.is_empty()) {
                line(ui, &Repository::default());
            }
            known.iter().for_each(|one| line(ui, one));
        });
        chosen
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::app::fake;

    /// Shows a folder with two repositories and no Git of its own.
    pub fn fill(app: &mut App) {
        let folder = app.view_folder();
        app.viewers.folder = folder.clone();
        app.branches();
        app.hear_branches(&folder, Ok(json!({ "isRepo": false, "refs": [] })));
        app.viewers.scope = Scope::All;
        app.viewers.repos = Some(read(&answer()));
        app.viewers.asked_scope = (app.scope(), app.edits_here());
        app.hear_changes(app.viewers.asked_changes, Ok(answer()));
        app.viewers.open_changes.insert("group/shop/a.rs".into());
    }

    fn answer() -> Value {
        let diff =
            |path: &str| format!("diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -1 +1 @@\n-a\n+b\n");
        json!({ "repositories": [
            { "path": "lost", "problem": "moved" },
            { "path": "quiet", "branch": "main", "files": 0, "additions": 0, "deletions": 0, "diff": "" },
            { "path": "group/shop", "branch": "dev", "files": 1, "additions": 1, "deletions": 1, "diff": diff("group/shop/a.rs") },
        ] })
    }

    /// A window with Changes open in a folder that has no repository itself.
    fn window() -> (App, fake::Wire) {
        let (mut app, mut wire) = crate::shots::tests::busy();
        app.open_view(View::Changes);
        let folder = app.view_folder();
        app.viewers.folder = folder.clone();
        app.branches();
        app.hear_branches(&folder, Ok(json!({ "isRepo": false, "refs": [] })));
        drop((wire.asked("review.getRepositories"), wire.asked("review.getDiffPreview")));
        (app, wire)
    }

    #[test]
    fn a_folder_of_projects_shows_all_of_them_and_then_the_chosen_one() {
        let (mut app, mut wire) = window();
        assert_eq!(app.scope(), Scope::All);
        app.follow_scope();
        let asked = wire.asked("review.getRepositories").1;
        assert_eq!(asked["diffs"], true);
        app.hear_changes(app.viewers.asked_changes, Ok(answer()));
        let Some(Ok(files)) = &app.viewers.changes else { panic!() };
        assert_eq!(files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(), ["group/shop/a.rs"]);
        // One that cannot be read says why.
        app.viewers.repo = Some("lost".into());
        assert!(app.repo_problem().is_some_and(|words| words.contains("moved")));
        app.viewers.repo = None;
        app.settle_repo();
        assert_eq!(app.repo_problem(), None);
        // The one with changes is first.
        assert_eq!(app.chosen_repo(), "group/shop");

        app.choose_scope(Scope::One, Some("quiet".into()));
        let asked = wire.asked("review.getDiffPreview").1;
        assert_eq!(asked["cwd"], format!("{}/quiet", app.view_folder()));
        assert_eq!(asked["prefix"], "quiet/");
        assert_eq!(app.repo_folder(), format!("{}/quiet", app.view_folder()));
    }

    #[test]
    fn repo_lists_the_files_of_the_chosen_repository() {
        let (mut app, mut wire) = window();
        app.hear_repos(&app.view_folder(), Ok(answer()));
        app.open_view(View::Repo);
        app.repo.tab = crate::repo::RepoTab::Code;
        let ctx = app.ctx.clone();
        let area = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(800.0, 600.0));
        let draw = |app: &mut App| {
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(area), ..Default::default() }, |ui| {
                app.repo_view(ui, area);
            });
            out.textures_delta.clear();
        };
        let mut lists = |app: &mut App, folder: &str| {
            draw(app);
            while wire.asked("projects.listEntries").1["directoryPath"] != folder {}
        };
        lists(&mut app, "group/shop");
        app.choose_scope(Scope::One, Some("quiet".into()));
        lists(&mut app, "quiet");
        app.repo.code_path = "src".into();
        lists(&mut app, "quiet/src");
        // The README is read from the same place, and hiding the panel does not forget the choice.
        let entries = json!({ "entries": [{ "path": "quiet/README.md", "kind": "file" }] });
        app.hear_folder("quiet".into(), Ok(entries));
        app.repo.code_path.clear();
        draw(&mut app);
        assert_eq!(app.repo.readme_path.as_deref(), Some("quiet/README.md"));
        app.close_views();
        assert_eq!(app.chosen_repo(), "quiet");
    }

    #[test]
    fn what_a_chat_edited_shows_without_git() {
        let (mut app, mut wire) = window();
        app.hear_repos(&app.view_folder(), Ok(json!({ "repositories": [] })));
        assert!(app.is_without_git());
        let item =
            json!({ "id": "edit", "ordinal": 90, "type": "file_change", "status": "completed", "fileName": "a" });
        let event = json!({ "type": "turn-item.updated", "payload": item });
        let _ = app.conversation.apply(json!({ "kind": "event", "sequence": 2, "event": event }));
        assert_eq!((app.edits_here(), app.scope()), (1, Scope::Chat));
        app.follow_scope();
        assert_eq!(wire.asked("review.getThreadEdits").1["threadId"], "a");
        let diff = "diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1 +1 @@\n-a\n+b\n";
        app.hear_changes(app.viewers.asked_changes, Ok(json!({ "edits": [{ "path": "a", "diff": diff }] })));
        assert!(matches!(&app.viewers.changes, Some(Ok(files)) if files.len() == 1 && files[0].added == 1));
    }
}
