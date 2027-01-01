//! Choosing a branch: for the folder of a new thread, and to compare changes with.

use crate::app::{App, Topic};
use crate::bar::{menu_choice, menu_words};
use crate::keyboard::{field_id, list_keys};
use crate::mascot::Scene;
use crate::peek::Keyed;
use crate::reader::Hint;
use crate::theme::{self, Icon, Type, icons, sm, tint, xs};
use crate::title_menu;
use crate::viewers::View;
use eframe::egui::{self, Rect, Response, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    pub current: bool,
    pub usual: bool,
}

#[derive(Default)]
pub struct Branches {
    /// The folder the list belongs to.
    folder: String,
    all: Vec<Branch>,
    /// The server looked, and the folder does not belong to Git.
    no_git: bool,
    asked: Option<std::time::Instant>,
    search: String,
    /// The one that Enter takes.
    marked: usize,
}

/// Which changes are on screen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Compare {
    /// With the branch of this name, or the usual one.
    #[default]
    Branch,
    Uncommitted,
    /// What the reply with this number did.
    Turn(i64),
    /// What one commit did: its id and its first line.
    Commit(String, String),
}

/// A button that names what is chosen and opens a menu, at most `most` wide without its arrow. Gives its right end too.
pub fn chooser(ui: &Ui, left: f32, top: f32, look: Type, name: &str, id: &str, most: f32) -> (Response, f32) {
    let painter = ui.painter();
    let words = look.lay(painter, name, most.min(180.0));
    let rect = Rect::from_min_size(pos2(left, top), vec2(words.size().x + 32.0, 24.0));
    let response = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    let since = crate::motion::mark(ui);
    if look.color == theme::text() {
        crate::key::plain(ui, &response, rect, 8.0);
    } else if response.hovered() {
        theme::fill(painter, rect, 8.0, theme::hover());
    }
    painter.galley(rect.min + vec2(8.0, 12.0 - words.size().y / 2.0), words, look.color);
    icons::CHEVRON_DOWN.at(painter, pos2(rect.right() - 20.0, rect.top() + 5.0), 14.0, theme::tint(look.color, 0.7));
    crate::motion::press(ui, &response, since);
    (response.on_hover_cursor(egui::CursorIcon::PointingHand).hint(name), rect.right())
}

/// A button below the box: an icon and words that light up under the pointer. Gives its right end too.
fn quiet_button(ui: &Ui, left: f32, top: f32, icon: Icon, name: &str, id: &str, most: f32) -> (Response, f32) {
    let painter = ui.painter();
    let words = xs(theme::muted()).lay(painter, name, most);
    let rect = Rect::from_min_size(pos2(left, top), vec2(words.size().x + 34.0, 24.0));
    let response = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    if response.hovered() {
        theme::fill(painter, rect, 8.0, theme::hover());
    }
    icon.draw(painter, pos2(rect.left() + 14.0, rect.center().y), 12.0, theme::muted());
    painter.galley(rect.min + vec2(26.0, 12.0 - words.size().y / 2.0), words, theme::muted());
    (response.on_hover_cursor(egui::CursorIcon::PointingHand), rect.right())
}

impl Branches {
    /// The branches with the words of the search field.
    fn found(&self) -> Vec<Branch> {
        let search = self.search.trim().to_lowercase();
        self.all.iter().filter(|branch| branch.name.to_lowercase().contains(&search)).cloned().collect()
    }

    /// The list is about to open, with this branch marked.
    fn begin(&mut self, chosen: Option<&str>) {
        self.search.clear();
        self.marked = self.all.iter().position(|branch| chosen == Some(&*branch.name)).unwrap_or(0);
    }

    /// The branch of a folder, if it is known.
    pub fn current_of(&self, folder: &str) -> Option<String> {
        let current = self.all.iter().find(|branch| branch.current && self.folder == folder)?;
        Some(current.name.clone())
    }
}

impl App {
    /// The branches of the open folder. Asks for them if they are not here yet.
    pub fn branches(&mut self) -> &[Branch] {
        self.branches_in(self.view_folder())
    }

    fn branches_in(&mut self, folder: String) -> &[Branch] {
        if self.branches.folder != folder && !folder.is_empty() && self.connected {
            self.branches = Branches { folder: folder.clone(), ..Branches::default() };
            self.look_for_branches();
        }
        &self.branches.all
    }

    /// Whether the open folder has changes to show. As long as nobody knows, it does.
    pub fn has_git(&self) -> bool {
        !(self.branches.no_git && self.branches.folder == self.view_folder())
    }

    /// What Changes and Repo show in a folder without Git, with a button that begins it.
    pub fn no_git_page(&mut self, ui: &mut Ui, area: Rect) {
        let words = "What the agent edits shows up here. Git adds the rest.";
        let end =
            crate::mascot::state(ui, area.with_max_y(area.bottom() - 48.0), Scene::Folder, "No Git here yet", words);
        let place = Rect::from_min_size(pos2(area.center().x - 70.0, end + 16.0), vec2(140.0, 32.0));
        if crate::composer::button(ui, place, "Start Git here", "start git", true).clicked() {
            let folder = self.view_folder();
            self.ask("vcs.init", json!({ "cwd": folder }), Topic::GitInit(folder.clone()));
        }
    }

    pub fn hear_git_init(&mut self, folder: &str, outcome: Result<Value, String>) {
        if let Err(problem) = outcome {
            return self.say(format!("Git did not start here. {problem}"));
        }
        if folder == self.view_folder() {
            self.branches.folder = folder.to_owned();
            self.look_for_branches();
            self.load_changes();
            self.load_repos();
            self.inspect_repo();
        }
    }

    pub fn look_for_branches(&mut self) {
        let folder = self.branches.folder.clone();
        self.branches.asked = Some(std::time::Instant::now());
        self.ask("vcs.listRefs", json!({ "cwd": folder, "limit": 200 }), Topic::Branches(folder.clone()));
    }

    pub fn hear_branches(&mut self, folder: &str, outcome: Result<Value, String>) {
        let branches = match folder {
            _ if self.branches.folder == folder => &mut self.branches,
            _ if self.viewers.nested.folder == folder => &mut self.viewers.nested,
            _ => return,
        };
        // A folder without Git has no branches, which is no mistake.
        let answer = outcome.unwrap_or_default();
        branches.no_git = answer["isRepo"] == false;
        let refs = answer["refs"].as_array().into_iter().flatten();
        branches.all = refs
            .filter_map(|one| {
                let name = one["name"].as_str()?.to_owned();
                Some(Branch { name, current: one["current"] == true, usual: one["isDefault"] == true })
            })
            .collect();
        self.settle_repo();
    }

    /// The branch that is taken when the person did not choose one.
    pub fn usual_branch(&mut self) -> Option<String> {
        let all = self.branches();
        let usual = all.iter().find(|branch| branch.usual).or_else(|| all.iter().find(|branch| branch.current));
        usual.map(|branch| branch.name.clone())
    }

    /// The list of branches with a field to search in. Gives the one that was clicked.
    pub fn branch_list(&mut self, ui: &mut Ui, chosen: Option<&str>) -> Option<String> {
        let id = field_id(ui, "branches");
        if ui.ctx().read_response(id).is_none() {
            self.branches.begin(chosen);
        }
        ui.set_width(260.0);
        let (line, _) = ui.allocate_exact_size(vec2(260.0, 32.0), Sense::hover());
        icons::SEARCH.at(ui.painter(), line.min + vec2(8.0, 9.0), 14.0, theme::muted());
        let field = Rect::from_min_size(line.min + vec2(30.0, 6.0), vec2(220.0, 20.0));
        let count = self.branches.found().len();
        let (mut moved, enter) = list_keys(ui, &mut self.branches.marked, count);
        let edit = egui::TextEdit::singleline(&mut self.branches.search).frame(egui::Frame::NONE);
        let edit = edit.id(id);
        let edit = ui.put(field, edit.margin(egui::Margin::ZERO).font(sm(theme::text()).format().font_id));
        if self.branches.search.is_empty() {
            sm(theme::muted()).at(ui.painter(), field.min, "Search refs...");
        }
        if edit.changed() {
            (self.branches.marked, moved) = (0, true);
        }
        if !edit.has_focus() {
            edit.request_focus();
        }
        let shown = self.branches.found();
        let mut clicked = None;
        if shown.is_empty() {
            let (line, _) = ui.allocate_exact_size(vec2(260.0, 30.0), Sense::hover());
            sm(theme::muted()).label(ui, line.min + vec2(8.0, 5.0), "No refs found.");
        }
        egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
            for (place, branch) in shown.iter().enumerate() {
                let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
                if response.hovered() && ui.input(|input| input.pointer.is_moving()) {
                    self.branches.marked = place;
                }
                let marked = place == self.branches.marked;
                if marked && moved {
                    response.scroll_to_me(None);
                }
                let icon = if chosen == Some(branch.name.as_str()) { icons::CHECK } else { icons::GIT_BRANCH };
                if ui.is_rect_visible(row) {
                    let word = if branch.current { "current" } else { "" };
                    let word = xs(theme::row_small(marked)).lay(ui.painter(), word, 60.0);
                    let place = row.with_max_x(row.right() - word.size().x);
                    theme::row(ui.painter(), row, 8.0, marked);
                    icon.at(ui.painter(), row.min + vec2(8.0, 7.0), 16.0, theme::row_icon(marked));
                    menu_words(ui, place, None, &branch.name, false);
                    ui.painter().galley(pos2(place.right() - 8.0, row.top() + 7.0), word, theme::muted());
                }
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() || (marked && enter) {
                    clicked = Some(branch.name.clone());
                }
            }
        });
        if clicked.is_some() {
            self.branches.search.clear();
            ui.close();
        }
        clicked
    }

    /// Where a new thread works: in the folder of the project or in a copy of its own. At the end of
    /// the line stands the branch of the folder, or the one the copy starts from.
    pub fn workspace_choice(&mut self, ui: &mut Ui, left: f32, top: f32, end: f32) {
        let key = self.draft_key();
        let has_branches = !self.branches().is_empty();
        // An agent can have changed the branch since the last look.
        if has_branches && self.branches.asked.is_none_or(|asked| asked.elapsed().as_secs() >= 10) {
            self.look_for_branches();
        }
        if !self.has_git() {
            return;
        }
        let chosen = self.composer.worktrees.get(&key).cloned();
        let beside = self.composer.folders.contains_key(&key);
        let name = match (beside, chosen.is_some()) {
            (true, _) => "Current worktree",
            (_, true) => "New worktree",
            _ => "Current checkout",
        };
        // The branch needs some of the room too.
        let most = if end - left > 270.0 { 180.0 } else { ((end - left) / 2.0 - 20.0).max(40.0) };
        let (response, right) = quiet_button(ui, left, top, icons::FOLDER, name, "workspace", most);
        if !has_branches {
            return;
        }
        let response = response.keys(self, "Choose workspace", "composer.workspace");
        self.open_menu(&response, "workspace");
        egui::Popup::menu(&response).align(egui::RectAlign::BOTTOM_START).show(|ui| {
            ui.set_width(210.0);
            crate::bar::menu_label(ui, "Workspace");
            let icon = |on: bool| Some(if on { icons::CHECK } else { icons::FOLDER });
            if beside {
                let worktree = menu_choice(ui, icon(true), "Current worktree", true);
                self.mark_chosen(&worktree, true);
            }
            let is_usual = chosen.is_none() && !beside;
            let checkout = menu_choice(ui, icon(is_usual), "Current checkout", is_usual);
            self.mark_chosen(&checkout, is_usual);
            if checkout.clicked() {
                self.composer.folders.remove(&key);
                self.composer.worktrees.remove(&key);
                self.composer.focus = true;
            }
            let worktree = menu_choice(ui, icon(chosen.is_some()), "New worktree", chosen.is_some());
            self.mark_chosen(&worktree, chosen.is_some());
            if worktree.clicked()
                && let Some(branch) = self.usual_branch()
            {
                self.composer.folders.remove(&key);
                self.composer.worktrees.insert(key.clone(), branch);
                self.composer.focus = true;
            }
        });
        // The branch of another folder is not known here.
        if beside {
            return;
        }
        let current = self.branches.all.iter().find(|branch| branch.current).map(|branch| branch.name.clone());
        let Some(branch) = chosen.clone().or(current) else { return };
        let words = if chosen.is_some() { format!("From {branch}") } else { branch.clone() };
        let room = (end - right - 40.0).min(240.0);
        if room < 20.0 {
            return;
        }
        let width = xs(theme::muted()).lay(ui.painter(), &words, room).size().x + 34.0;
        let (response, _) = quiet_button(ui, end - width, top, icons::GIT_BRANCH, &words, "branch", room);
        let response = response.keys(self, "Choose branch", "composer.branch");
        self.open_menu(&response, "branch");
        egui::Popup::menu(&response)
            .align(egui::RectAlign::TOP_END)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                let Some(other) = self.branch_list(ui, Some(&branch)) else { return };
                self.composer.focus = true;
                if chosen.is_some() {
                    self.composer.worktrees.insert(key.clone(), other);
                } else if other != branch {
                    let folder = self.branches.folder.clone();
                    let payload = json!({ "cwd": folder, "refName": other });
                    self.ask("vcs.switchRef", payload, Topic::SwitchedBranch(folder));
                }
            });
    }

    /// The folder has another branch now, or Git refused, for example because changes would be lost.
    pub fn hear_switched_branch(&mut self, folder: &str, outcome: Result<Value, String>) {
        if let Err(problem) = outcome {
            self.say(format!("The branch was not changed. {problem}"));
        }
        if self.branches.folder == folder {
            self.look_for_branches();
        }
    }

    /// How the server makes the folder of a new thread.
    pub fn workspace_strategy(&mut self) -> Value {
        let key = self.draft_key();
        if let Some(folder) = self.composer.folders.get(&key) {
            return json!({ "type": "existing_worktree", "worktreePath": folder });
        }
        match self.composer.worktrees.remove(&key) {
            Some(branch) => {
                let fresh = self.config.settings["newWorktreesStartFromOrigin"] == true;
                json!({ "type": "worktree", "baseRef": branch, "startFromOrigin": fresh })
            }
            None => json!({ "type": "root" }),
        }
    }

    /// Which changes are shown, and with which branch they are compared.
    pub fn compare_choice(&mut self, ui: &mut Ui, left: f32, top: f32) {
        // A repository below the folder has branches of its own.
        let nested = self.repo_folder() != self.view_folder();
        if nested {
            std::mem::swap(&mut self.branches, &mut self.viewers.nested);
        }
        self.compare_menus(ui, left, top);
        if nested {
            std::mem::swap(&mut self.branches, &mut self.viewers.nested);
        }
    }

    fn compare_menus(&mut self, ui: &mut Ui, left: f32, top: f32) {
        let compare = self.viewers.compare.clone();
        let name = match &compare {
            Compare::Branch => "Changes".to_owned(),
            Compare::Uncommitted => "Uncommitted".to_owned(),
            Compare::Turn(turn) if self.turns_with_changes().first().is_some_and(|(last, _)| last == turn) => {
                "Latest turn".to_owned()
            }
            Compare::Turn(turn) => format!("Turn {turn}"),
            Compare::Commit(_, subject) => subject.clone(),
        };
        let look = xs(theme::text()).weight(500.0);
        let (response, right) = chooser(ui, left, top, look, &name, "which changes", 180.0);
        if response.clicked() {
            self.load_commits();
        }
        egui::Popup::menu(&response).frame(title_menu::frame()).gap(4.0).show(|ui| {
            ui.set_width(150.0);
            let mut chosen = None;
            let turns = self.turns_with_changes();
            let mut kinds = vec![(Compare::Branch, "Changes"), (Compare::Uncommitted, "Uncommitted")];
            kinds.extend(turns.first().map(|(turn, _)| (Compare::Turn(*turn), "Latest turn")));
            for (one, name) in kinds {
                if title_menu::option(ui, name, "", one == compare).clicked() {
                    chosen = Some(one);
                }
            }
            if !turns.is_empty() {
                title_menu::more(ui, "Turn", |ui| {
                    ui.set_width(148.0);
                    egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                        for (turn, at) in &turns {
                            let one = Compare::Turn(*turn);
                            let at = at.map(|at| crate::clock::stamp(at, self.now)).unwrap_or_default();
                            if title_menu::option(ui, &format!("Turn {turn}"), &at, one == compare).clicked() {
                                chosen = Some(one);
                            }
                        }
                    });
                });
            }
            let commits = self.viewers.commits.clone();
            title_menu::more(ui, "Commits", |ui| {
                ui.set_width(300.0);
                if commits.is_empty() {
                    let (row, _) = ui.allocate_exact_size(vec2(300.0, 28.0), Sense::hover());
                    sm(theme::muted()).label(ui, row.min + vec2(8.0, 4.0), "No commits on this branch.");
                }
                egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    for (id, subject) in &commits {
                        let on = matches!(&compare, Compare::Commit(known, _) if known == id);
                        if title_menu::option(ui, subject, "", on).clicked() {
                            chosen = Some(Compare::Commit(id.clone(), subject.clone()));
                        }
                    }
                });
            });
            if chosen.is_some() {
                ui.close();
            }
            let here = self.repo_folder() == self.view_folder();
            if here && self.open.is_some() && title_menu::option(ui, "This chat", "", false).clicked() {
                ui.close();
                self.viewers.scope = crate::repos::Scope::Chat;
            }
            if let Some(chosen) = chosen {
                self.viewers.compare = chosen;
                self.viewers.changes = None;
                self.load_changes();
            }
        });
        self.branches_in(self.repo_folder());
        let current = self.branches.all.iter().find(|branch| branch.current).map(|branch| branch.name.clone());
        if compare == Compare::Branch
            && let Some(current) = current
        {
            let line = top + 4.0;
            let at = pos2(right + 12.0, line);
            let from = xs(theme::muted()).fit(ui, at, &current, 120.0).rect.right();
            icons::ARROW_RIGHT.at(ui.painter(), pos2(from + 9.0, top + 5.0), 14.0, tint(theme::muted(), 0.7));
            let base = self.viewers.base.clone();
            let name = base.as_deref().unwrap_or("Automatic");
            let (response, _) = chooser(ui, from + 30.0, top, xs(theme::muted()), name, "with", 120.0);
            let response = match self.viewers.compared_with.as_ref().filter(|_| base.is_none()) {
                Some(usual) => response.hint(format!("Compared with {usual}")),
                None => response,
            };
            egui::Popup::menu(&response).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                let automatic =
                    menu_choice(ui, base.is_none().then_some(icons::CHECK), "Automatic", base.is_none()).clicked();
                let other = self.branch_list(ui, base.as_deref());
                if automatic {
                    ui.close();
                }
                if automatic || other.is_some() {
                    self.viewers.base = other;
                    self.viewers.changes = None;
                    self.load_changes();
                }
            });
        }
    }

    /// The replies of the open thread that have ended and whose changes are known, the last one first.
    fn turns_with_changes(&self) -> Vec<(i64, Option<i64>)> {
        // The steps of a chat are those of its own folder.
        if self.repo_folder() != self.view_folder() {
            return Vec::new();
        }
        let open = &self.conversation;
        let ended = open.runs.values().filter(|run| run.completed_at.is_some());
        let known = ended.filter(|run| open.snapshot_after(run.ordinal).is_some());
        let mut turns: Vec<_> = known.map(|run| (run.ordinal, run.completed_at)).collect();
        turns.sort_by_key(|(turn, _)| std::cmp::Reverse(*turn));
        turns
    }

    fn load_commits(&mut self) {
        let mut payload = json!({ "cwd": self.repo_folder() });
        if let Some(base) = &self.viewers.base {
            payload["baseRef"] = base.clone().into();
        }
        self.ask("review.getBranchCommits", payload, Topic::Commits);
    }

    pub fn hear_commits(&mut self, outcome: Result<Value, String>) {
        let answer = outcome.unwrap_or_default();
        let commits = answer["commits"].as_array().into_iter().flatten();
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        self.viewers.commits = commits.map(|commit| (text(&commit["sha"]), text(&commit["subject"]))).collect();
    }

    pub fn load_changes(&mut self) {
        if !self.viewers.tabs.contains(&View::Changes) {
            return;
        }
        if self.load_scope() {
            return;
        }
        self.load_repos();
        let mut payload = json!({ "cwd": self.repo_folder(), "ignoreWhitespace": !self.viewers.whitespace });
        let repo = self.chosen_repo();
        if !repo.is_empty() {
            payload["prefix"] = format!("{repo}/").into();
        }
        if let Compare::Turn(turn) = self.viewers.compare {
            let payload = json!({
                "threadId": self.open, "fromTurnCount": turn - 1, "toTurnCount": turn,
                "ignoreWhitespace": !self.viewers.whitespace,
            });
            self.asked_changes += 1;
            self.viewers.asked_changes = self.asked_changes;
            self.ask("orchestration.getTurnDiff", payload, Topic::Changes(self.viewers.asked_changes));
            return;
        }
        match &self.viewers.compare {
            Compare::Branch => {
                if let Some(base) = &self.viewers.base {
                    payload["baseRef"] = base.clone().into();
                }
            }
            Compare::Uncommitted | Compare::Turn(_) => {}
            Compare::Commit(id, _) => payload["commitSha"] = id.clone().into(),
        }
        self.asked_changes += 1;
        self.viewers.asked_changes = self.asked_changes;
        self.ask("review.getDiffPreview", payload, Topic::Changes(self.viewers.asked_changes));
    }

    pub fn hear_changes(&mut self, asked: u64, outcome: Result<Value, String>) {
        // The person chose something else meanwhile.
        if asked != self.viewers.asked_changes {
            return;
        }
        let kind = match self.viewers.compare {
            Compare::Branch => "branch-range",
            Compare::Uncommitted => "working-tree",
            Compare::Commit(..) => "commit",
            Compare::Turn(_) => "turn",
        };
        let mut with = None;
        let changes = outcome.map(|answer| {
            if answer["edits"].is_array()
                || answer["cwd"].is_null() && answer["repositories"].is_array() && kind != "turn"
            {
                return self.take_scope(&answer);
            }
            let sources = answer["sources"].as_array().cloned().unwrap_or_default();
            let source = sources.iter().find(|source| source["kind"] == kind).or(sources.first());
            with = source.and_then(|source| source["baseRef"].as_str()).map(str::to_owned);
            // The changes of a reply are the whole answer.
            let diff = source.unwrap_or(&answer)["diff"].as_str();
            let mut files = crate::diff::read(diff.unwrap_or_default());
            // A turn can have changed other repositories too.
            for other in answer["repositories"].as_array().into_iter().flatten() {
                let folder = other["relativePath"].as_str().unwrap_or_default();
                let more = crate::diff::read(other["diff"].as_str().unwrap_or_default());
                files.extend(more.into_iter().map(|mut file| {
                    file.path = format!("{folder}/{}", file.path);
                    file
                }));
            }
            files
        });
        if kind == "branch-range" {
            self.viewers.compared_with = with;
        }
        // The comment being written stays with its line. Without it, its words go to the message box.
        let lost = |files: &Vec<crate::diff::File>| {
            self.viewers.comment.take_if(|draft| !draft.follow(files)).filter(crate::review::Draft::is_begun)
        };
        let lost = changes.as_ref().ok().and_then(lost);
        self.viewers.changes = Some(changes);
        if let Some(draft) = lost {
            let (key, path) = (self.draft_key(), draft.path.clone());
            self.stored.put_text(&key, &draft.text());
            self.say(format!("The line of your comment in {path} is gone. Your words are in the message box."));
        }
    }
}
