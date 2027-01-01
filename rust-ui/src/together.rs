//! Several projects on the screen together: each has a side of the chat, and the list shows the agents of all of them.
//!
//! A project comes beside the one in front from its menu, from the window behind "+", or when it is dragged over the
//! chat. Which ones are together is kept with the tab that was there first.

use crate::app::App;
use crate::model::Thread;
use crate::multi::DRAFT;
use crate::split::{Side, Split};
use crate::stored::ProjectTab;

impl App {
    /// The project in front, and those beside it.
    pub fn projects_together(&self) -> Vec<String> {
        let front = self.project_id();
        let beside = self.stored.together.get(&self.active_tab_key()).into_iter().flatten();
        let is_there = |id: &&String| {
            Some(*id) != front.as_ref()
                && (self.is_laptop(id) || self.stored.tabs.iter().any(|tab| &tab.project == *id))
        };
        let beside: Vec<String> = beside.filter(is_there).cloned().collect();
        front.into_iter().chain(beside).collect()
    }

    /// Whether the window shows some projects beside each other, and not one or all.
    pub fn has_projects_together(&self) -> bool {
        self.stored.one_project && self.projects_together().len() > 1
    }

    pub fn is_together(&self, project: &str) -> bool {
        self.has_projects_together() && self.projects_together().iter().any(|id| id == project)
    }

    /// Brings back the projects that this one stood beside, when it was not the one in front there. Gives whether there
    /// were any.
    pub fn show_with_others(&mut self, project: &str) -> bool {
        let own = |id: &String| {
            let tab = self.stored.tabs.iter().find(|tab| &tab.id == id);
            tab.map_or_else(|| self.is_laptop(project), |tab| tab.project == project)
        };
        if self.stored.together.keys().any(own) {
            return false;
        }
        let holds = |(_, beside): &(&String, &Vec<String>)| beside.iter().any(|id| id == project);
        let Some(key) = self.stored.together.iter().find(holds).map(|(key, _)| key.clone()) else { return false };
        let tab = self.stored.tab(&key).map(|tab| tab.id.clone());
        if tab.is_none() && key != "home" {
            return false;
        }
        self.show_tab(tab);
        self.show_all_projects(false);
        self.focus_project(project);
        true
    }

    /// The project a pane belongs to. A chat from outside belongs to the one it ran in.
    pub fn project_of_pane(&self, id: &str) -> Option<String> {
        let Some(thread) = self.shell.threads.get(id) else {
            return (self.main_id() == Some(id)).then(|| self.project_id()).flatten();
        };
        match &thread.outside {
            Some(outside) => outside.project.clone(),
            None => Some(thread.project_id.clone()),
        }
    }

    /// The agent that a project shows first: the one it showed last, or its newest.
    fn thread_to_show(&self, project: &str) -> Option<String> {
        let fits = |thread: &&Thread| thread.project_id == project && thread.is_listed() && !thread.is_archived();
        let known = |id: &str| self.shell.threads.get(id).filter(fits);
        let tab = self.stored.tabs.iter().find(|tab| tab.project == project);
        let last = tab.and_then(|tab| self.thread_of_tab(tab)).or(self.stored.open.get(project).map(String::as_str));
        let newest = || self.shell.threads.values().filter(fits).max_by_key(|thread| thread.active_at());
        last.and_then(known).or_else(newest).map(|thread| thread.id.clone())
    }

    fn note_beside(&mut self, beside: Vec<String>) {
        let key = self.active_tab_key();
        if beside.is_empty() {
            self.stored.together.remove(&key);
        } else {
            self.stored.together.insert(key, beside);
        }
    }

    /// Makes another project the one in front, while all that is on the screen stays there.
    fn lead_project(&mut self, project: &str) {
        if self.project_id().as_deref() == Some(project) {
            return;
        }
        let (split, mut together) = (self.split(), self.projects_together());
        let key = self.active_tab_key();
        self.stored.together.remove(&key);
        self.stored.extra_threads.remove(&key);
        self.stored.splits.remove(&key);
        self.stored.active = self.tab_for(project);
        together.retain(|id| id != project);
        self.note_beside(together);
        self.sync_extra_threads_to_stored();
        if let Some(split) = split {
            self.stored.splits.insert(self.active_tab_key(), split);
        }
    }

    /// The tab of a project, which is made when there is none. None is Home.
    fn tab_for(&mut self, project: &str) -> Option<String> {
        if self.is_laptop(project) {
            return None;
        }
        if let Some(tab) = self.stored.tabs.iter().find(|tab| tab.project == project) {
            return Some(tab.id.clone());
        }
        let id = self.next_tab_id(project);
        self.stored.tabs.push(ProjectTab::with_id(id.clone(), project.to_owned(), None));
        Some(id)
    }

    /// Shows a project at this side of the pane `at`, or of all of them.
    pub fn add_project_beside(&mut self, project: &str, at: Option<&str>, side: Side) {
        if self.project_id().as_deref() == Some(project) || self.is_together(project) {
            self.stored.one_project = true;
            return self.focus_project(project);
        }
        self.choosing = false;
        self.tab_for(project);
        self.stored.used.insert(project.to_owned(), self.now);
        // What the front project remembers from before counts only while the window shows it so.
        let mut beside = self.projects_together().split_off(1);
        beside.retain(|id| self.main_threads().iter().any(|pane| self.project_of_pane(pane).as_ref() == Some(id)));
        beside.push(project.to_owned());
        self.stored.one_project = true;
        self.note_beside(beside);
        self.show_list();
        match self.thread_to_show(project) {
            Some(thread) => {
                self.draft_pane |= self.open.is_none();
                self.split_thread(&thread, at, side);
                self.forget_projects_without_panes();
            }
            None => self.draft_at_side(project, at, side),
        }
    }

    /// A project without agents begins with an empty box at its side.
    fn draft_at_side(&mut self, project: &str, at: Option<&str>, side: Side) {
        let room = self.split().unwrap_or_else(|| Split::chat(DRAFT));
        let held = self.open.clone();
        if let Some(before) = &held
            && let Some(split) = room.with(DRAFT, at, side)
            && split.holds(before)
        {
            self.extra_threads.push(before.clone());
            self.stored.splits.insert(self.active_tab_key(), split);
        }
        self.draft_here(project);
    }

    /// An empty box for this project in the place of the main pane.
    fn draft_here(&mut self, project: &str) {
        self.lead_project(project);
        self.show_draft();
        self.draft_pane = !self.extra_threads.is_empty();
        self.sync_extra_threads_to_stored();
        if self.draft_pane {
            self.focus_thread_pane(DRAFT);
        }
    }

    /// A new agent: in the pane that has the keyboard, when there are several.
    pub fn new_agent(&mut self) {
        let focused = self.focused_thread().map(str::to_owned);
        let project = focused.filter(|_| self.is_multi_chat()).and_then(|id| self.project_of_pane(&id));
        match project.filter(|project| self.shell.project(project).is_some() || self.is_laptop(project)) {
            Some(project) => self.new_agent_in(&project),
            None => self.show_draft(),
        }
    }

    /// The same for one project. It goes to the side of that project.
    pub fn new_agent_in(&mut self, project: &str) {
        if !self.is_multi_chat() {
            if self.is_together(project) && self.project_id().as_deref() != Some(project) {
                return self.draft_at_side(project, None, Side::Right);
            }
            if self.project_id().as_deref() != Some(project) {
                self.show_project(Some(project.to_owned()).filter(|id| !self.is_laptop(id)));
            }
            return self.show_draft();
        }
        if !self.draft_pane {
            let fits = |id: &&str| self.project_of_pane(id).as_deref() == Some(project);
            let focused = self.focused_thread().map(str::to_owned);
            let panes = self.main_threads();
            let place = focused.as_deref().filter(fits).or_else(|| panes.iter().map(String::as_str).find(fits));
            if let Some(place) = place.map(str::to_owned).or(focused) {
                self.lead_with(&place);
            }
        }
        self.draft_here(project);
    }

    /// Gives the keyboard to the side of a project.
    pub fn focus_project(&mut self, project: &str) {
        let fits = |id: &String| self.project_of_pane(id).as_deref() == Some(project);
        if let Some(pane) = self.main_threads().into_iter().find(fits) {
            return self.focus_thread_pane(&pane);
        }
        match self.thread_to_show(project) {
            Some(thread) => self.go_to_thread(&thread),
            None => self.new_agent_in(project),
        }
    }

    /// Opens a thread at the side of its project. Gives whether the window shows that project beside others.
    pub fn go_to_thread_together(&mut self, id: &str) -> bool {
        let project = self.project_of_pane(id);
        if !project.as_deref().is_some_and(|project| self.is_together(project)) {
            return false;
        }
        if self.is_thread_in_main(id) {
            self.choosing = false;
            self.leave_list();
            if self.is_multi_chat() {
                self.focus_thread_pane(id);
            }
            return true;
        }
        let fits = |pane: &&str| self.project_of_pane(pane) == project;
        let panes = self.main_threads();
        let place = self.focused_thread().filter(fits).or_else(|| panes.iter().map(String::as_str).find(fits));
        match place.map(str::to_owned) {
            None => {
                self.draft_pane |= self.open.is_none();
                self.split_thread(id, None, Side::Right);
            }
            Some(place) => self.put_in_pane(&place, id),
        }
        true
    }

    /// Takes a project off the screen, and leaves the others.
    pub fn put_project_away(&mut self, project: &str) {
        if !self.is_together(project) {
            return;
        }
        let rest: Vec<String> = self.projects_together().into_iter().filter(|id| id != project).collect();
        let panes = self.main_threads();
        for pane in panes
            .iter()
            .filter(|pane| self.project_of_pane(pane).as_deref() == Some(project))
            .cloned()
            .collect::<Vec<_>>()
        {
            if self.is_multi_chat() {
                self.close_thread_pane(&pane);
            }
        }
        let was_front = self.project_id().as_deref() == Some(project);
        if was_front && let Some(next) = rest.first() {
            self.lead_project(next);
        }
        let front = self.project_id();
        self.note_beside(rest.into_iter().filter(|id| Some(id) != front.as_ref()).collect());
        // The last pane was one of the project that left.
        let left = self.main_threads().first().and_then(|pane| self.project_of_pane(pane));
        if !self.is_multi_chat() && left.as_deref() == Some(project) {
            self.show_tab(self.stored.active.clone());
        }
    }

    /// Leaves only this project on the screen.
    pub fn show_project_alone(&mut self, project: &str) {
        for other in self.projects_together().into_iter().filter(|id| id != project) {
            self.put_project_away(&other);
        }
    }

    /// A project whose last pane was closed, or gave its place to another one, is not together with the others any more.
    pub fn forget_projects_without_panes(&mut self) {
        if !self.has_projects_together() {
            return;
        }
        let panes = self.main_threads();
        let shown: Vec<String> = panes.iter().filter_map(|pane| self.project_of_pane(pane)).collect();
        let together = self.projects_together();
        let rest: Vec<String> = together.into_iter().filter(|id| shown.contains(id)).collect();
        let Some(first) = rest.first().cloned() else { return };
        self.lead_project(&first);
        self.note_beside(rest.into_iter().filter(|id| *id != first).collect());
    }

    /// Whether the list has a heading for each project.
    pub fn is_grouped(&self) -> bool {
        self.list_projects().len() > 1
    }

    /// The agents in the order of the list, below their projects if there are several.
    pub fn agents_in_order(&self) -> Vec<&Thread> {
        let of = |projects: &[String]| -> Vec<&Thread> {
            self.shown_groups().flat_map(|group| self.shell.listed(projects, group)).collect()
        };
        self.list_projects().chunks(1).flat_map(of).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Project;

    /// The projects p with the open thread a, q with a thread, and r without one.
    fn window() -> App {
        let (mut app, _wire) = crate::app::fake::window();
        crate::theme::install(&app.ctx);
        let first = app.shell.projects[0].clone();
        app.shell.projects.push(Project { id: "r".into(), title: "empty".into(), ..first });
        app.shell.threads.values_mut().for_each(|thread| thread.latest_run_id = Some("r".into()));
        let model = app.shell.threads["a"].clone();
        let mut add = |id: &str, project: &str| {
            let thread = Thread { id: id.into(), project_id: project.into(), title: id.into(), ..model.clone() };
            app.shell.threads.insert(id.into(), thread);
        };
        add("a2", "p");
        add("q1", "q");
        add("q2", "q");
        app.shell.threads.retain(|_, thread| thread.project_id != "q" || thread.id.starts_with('q'));
        app.stored.open.insert("q".into(), "q1".into());
        app.stored.tabs = ["p", "q", "r"].map(ProjectTab::of).to_vec();
        app.show_project(Some("p".into()));
        app.go_to_thread("a");
        app.stored.one_project = true;
        app
    }

    #[test]
    fn projects_stand_beside_each_other_and_each_keeps_its_side() {
        let mut app = window();
        app.add_project_beside("q", None, Side::Right);
        assert_eq!(
            (app.main_threads(), app.projects_together()),
            (vec!["a".into(), "q1".into()], vec!["p".into(), "q".into()])
        );
        assert!(app.is_grouped());
        // A chat comes to the side of its project, whatever has the keyboard.
        app.focus_thread_pane("a");
        app.go_to_thread("q2");
        assert_eq!((app.main_threads(), app.focused_thread()), (vec!["a".into(), "q2".into()], Some("q2")));
        app.select_thread_in_multi("a2");
        assert_eq!((app.main_threads(), app.focused_thread()), (vec!["a2".into(), "q2".into()], Some("a2")));
        assert_eq!(app.project_id().as_deref(), Some("p"));
        app.focus_project("q");
        assert_eq!(app.focused_thread(), Some("q2"));
        app.new_agent_in("q");
        assert_eq!((app.project_id().as_deref(), app.list_projects()), (Some("q"), vec!["p".into(), "q".into()]));
        app.go_to_thread("q2");
        app.focus_thread_pane("a2");
        // Another tab shows its own, and this one is still as it was.
        app.show_project(Some("r".into()));
        assert!(!app.has_projects_together());
        // Each of the two brings back both.
        for (project, chat) in [("p", "a2"), ("q", "q2"), ("p", "a2")] {
            app.show_project(Some("r".into()));
            app.press_project(
                app.stored.tabs.iter().find(|tab| tab.project == project).map(|tab| tab.id.clone()),
                false,
            );
            assert_eq!((app.list_projects(), app.focused_thread()), (vec!["p".into(), "q".into()], Some(chat)));
            assert!(app.is_thread_in_main("a2") && app.is_thread_in_main("q2"));
        }
    }

    #[test]
    fn a_project_leaves_with_its_last_chat_and_the_other_one_stays() {
        for (closed, stays, chat) in [("q1", "p", "a"), ("a", "q", "q1")] {
            let mut app = window();
            app.add_project_beside("q", None, Side::Right);
            app.close_thread_pane(closed);
            assert_eq!((app.projects_together(), app.open.as_deref()), (vec![stays.to_owned()], Some(chat)));
            assert_eq!(app.project_id().as_deref(), Some(stays));
        }
        for (away, stays) in [("q", "p"), ("p", "q")] {
            let mut app = window();
            app.add_project_beside("q", None, Side::Right);
            app.put_project_away(away);
            assert_eq!((app.projects_together(), app.is_multi_chat()), (vec![stays.to_owned()], false));
        }
        let mut app = window();
        app.add_project_beside("q", None, Side::Right);
        app.show_project_alone("q");
        assert_eq!((app.projects_together(), app.open.as_deref()), (vec!["q".to_owned()], Some("q1")));
    }

    #[test]
    fn a_new_agent_begins_at_the_side_of_its_project() {
        let mut app = window();
        app.add_project_beside("r", None, Side::Right);
        assert_eq!((app.main_id(), app.project_id().as_deref()), (Some(DRAFT), Some("r")), "it has no chat yet");
        assert_eq!(app.main_threads().len(), 2);
        assert!(app.is_thread_in_main("a") && app.is_together("p"));
        // The chat that is open there stays when the other project gets one.
        app.go_to_thread("a2");
        assert_eq!((app.main_id(), app.is_thread_in_main("a2")), (Some(DRAFT), true));

        let mut app = window();
        app.add_project_beside("q", None, Side::Right);
        app.new_agent_in("p");
        assert_eq!((app.main_id(), app.project_id().as_deref()), (Some(DRAFT), Some("p")));
        assert!(app.is_thread_in_main("q1") && !app.is_thread_in_main("a"));
        app.go_to_thread("a");
        assert_eq!((app.open.as_deref(), app.main_threads().len(), app.draft_pane), (Some("a"), 2, false));
    }
}
