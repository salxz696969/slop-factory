//! Cross-window project tab dragging (Chrome-style detach into a new window, merge into another window,
//! Ctrl+drag copy) and full tab state transfer so drafts, attachments, scroll positions, views, browser
//! tabs and terminal layouts travel intact.

use crate::attach::Attached;
use crate::browser::KeptTab;
use crate::drafts::{Answers, Editing};
use crate::model::ModelSelection;
use crate::panes::Group;
use crate::stored::ProjectTab;
use crate::timeline::Place;
use crate::viewers::View;
use eframe::egui::{Color32, Pos2, Rect, ViewportId, pos2, vec2};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

/// Physical-pixel geometry of the projects at the left or upper edge of one window, updated each frame so cross-window hit testing
/// works accurately across monitors with different display scaling.
#[derive(Clone, Debug)]
pub struct WindowMetrics {
    /// The strip that the projects stand in.
    pub strip_phys: Rect,
    /// They stand beside each other, and not below each other.
    pub across: bool,
    pub ppp: f32,
    /// The middle of each project there along the strip.
    pub tab_centers_phys: Vec<f32>,
    pub minimized: bool,
}

/// Live state of a project tab drag that has left its origin tab bar.
#[derive(Clone, Debug)]
pub struct ActiveCrossDrag {
    pub source: ViewportId,
    pub label: String,
    pub color: Color32,
    pub tab_width: f32,
    pub copy: bool,
    /// Pointer position in logical desktop points for positioning the floating tear-off preview window.
    pub screen_points: Pos2,
    /// If hovering over another window's tab bar: (target window, insertion index).
    pub target: Option<(ViewportId, usize)>,
}

/// Completed cross-window drop waiting for `Windows::ui` to execute.
#[derive(Clone, Debug)]
pub enum PendingDrop {
    Detach { source: ViewportId, tab_id: String, copy: bool, pos_points: Pos2 },
    Merge { source: ViewportId, target: ViewportId, tab_id: String, insert_at: usize, copy: bool },
}

/// Shared between `Windows` and every `App` so source and target windows stay in lockstep on the same frame.
#[derive(Default)]
pub struct CrossDrag {
    pub active: Option<ActiveCrossDrag>,
    pub windows: HashMap<ViewportId, WindowMetrics>,
    pub pending: Option<PendingDrop>,
}

impl CrossDrag {
    /// Finds the non-minimized window (other than `source`) whose tab bar drop zone contains `screen_phys`,
    /// along with the exact tab insertion index.
    pub fn find_target(&self, source: ViewportId, screen_phys: Pos2) -> Option<(ViewportId, usize)> {
        for (&id, metrics) in &self.windows {
            if id == source || metrics.minimized {
                continue;
            }
            let around = if metrics.across { vec2(12.0, 36.0) } else { vec2(36.0, 12.0) };
            if metrics.strip_phys.expand2(around * metrics.ppp).contains(screen_phys) {
                let at = if metrics.across { screen_phys.x } else { screen_phys.y };
                let index = insertion_index(&metrics.tab_centers_phys, at);
                return Some((id, index));
            }
        }
        None
    }

    /// Removes metrics for closed windows.
    pub fn remove_window(&mut self, id: ViewportId) {
        self.windows.remove(&id);
        if self.active.as_ref().is_some_and(|drag| drag.source == id) {
            self.active = None;
        }
        if let Some(drag) = self.active.as_mut()
            && drag.target.is_some_and(|(target, _)| target == id)
        {
            drag.target = None;
        }
    }
}

/// Computes where a dragged tab should be inserted given the centers of the existing ones.
pub fn insertion_index(centers: &[f32], at: f32) -> usize {
    centers.iter().take_while(|&&center| at > center).count()
}

/// Converts a local viewport point into virtual-desktop physical pixels.
pub fn to_screen_phys(inner_rect: Rect, local_pos: Pos2, ppp: f32) -> Pos2 {
    pos2((inner_rect.min.x + local_pos.x) * ppp, (inner_rect.min.y + local_pos.y) * ppp)
}

/// Everything that belongs to a single project tab when moving or copying it between windows.
#[derive(Default)]
pub struct TabTransfer {
    pub tab: ProjectTab,
    pub drafts: BTreeMap<String, String>,
    pub replies: BTreeMap<String, Value>,
    pub editing: BTreeMap<String, Editing>,
    pub answers: BTreeMap<String, Answers>,
    pub restoring: BTreeMap<String, Vec<Value>>,
    pub records: BTreeMap<String, Value>,
    pub attachments: BTreeMap<String, Vec<Attached>>,
    pub models: BTreeMap<String, ModelSelection>,
    pub modes: BTreeMap<String, String>,
    pub worktrees: BTreeMap<String, String>,
    pub folders: BTreeMap<String, String>,
    pub place: Option<Place>,
    pub views: Option<(Vec<View>, usize)>,
    pub beside: Option<Vec<String>>,
    pub terminals: Option<Vec<Group>>,
    pub browser_tabs: Vec<(String, KeptTab)>,
    pub browser_open: bool,
}

fn matches_tab_key(tab: &ProjectTab, key: &str) -> bool {
    if tab.is_distinct() {
        let prefix = format!("tab:{}:", tab.id);
        let ans_prefix = format!("answer:tab:{}:", tab.id);
        key.starts_with(&prefix) || key.starts_with(&ans_prefix)
    } else {
        let new_key = format!("new:{}", tab.project);
        if key == new_key {
            return true;
        }
        if let Some(thread) = &tab.thread {
            let ans_prefix = format!("answer:{thread}:");
            return key == thread || key.starts_with(&ans_prefix);
        }
        false
    }
}

fn rekey_for_distinct(old_tab: &ProjectTab, new_id: &str, key: &str) -> String {
    if old_tab.is_distinct() {
        let old_prefix = format!("tab:{}:", old_tab.id);
        let old_ans = format!("answer:tab:{}:", old_tab.id);
        if let Some(rest) = key.strip_prefix(&old_prefix) {
            return format!("tab:{new_id}:{rest}");
        }
        if let Some(rest) = key.strip_prefix(&old_ans) {
            return format!("answer:tab:{new_id}:{rest}");
        }
    } else {
        let new_key = format!("new:{}", old_tab.project);
        if key == new_key {
            return format!("tab:{new_id}:new");
        }
        if let Some(thread) = &old_tab.thread {
            if key == thread {
                return format!("tab:{new_id}:{thread}");
            }
            let old_ans = format!("answer:{thread}:");
            if let Some(rest) = key.strip_prefix(&old_ans) {
                return format!("answer:tab:{new_id}:{thread}:{rest}");
            }
        }
    }
    key.to_owned()
}

fn take_matching<T>(map: &mut BTreeMap<String, T>, tab: &ProjectTab) -> BTreeMap<String, T> {
    let keys: Vec<String> = map.keys().filter(|key| matches_tab_key(tab, key)).cloned().collect();
    let mut taken = BTreeMap::new();
    for key in keys {
        if let Some(value) = map.remove(&key) {
            taken.insert(key, value);
        }
    }
    taken
}

impl crate::app::App {
    /// Extracts a project tab and its associated state for detaching into a new window or merging into another.
    /// When `copy` is true (Ctrl+drag), the source tab stays intact and the returned transfer gets a fresh tab id
    /// with independent drafts. When `copy` is false, the tab is removed from this window (keeping Home open if it
    /// was the last project tab).
    pub fn extract_tab(&mut self, tab_id: &str, copy: bool) -> Option<TabTransfer> {
        let index = self.stored.tabs.iter().position(|tab| tab.id == tab_id)?;
        let mut tab = self.stored.tabs[index].clone();
        let is_active = self.stored.active.as_deref() == Some(tab_id);
        if is_active {
            tab.thread.clone_from(&self.open);
        }
        let thread = tab.thread.clone();
        let place = if is_active {
            self.timeline.place.clone()
        } else {
            thread.as_ref().and_then(|id| self.places.get(id).cloned())
        };
        let (views, beside) = if is_active {
            let views = self.viewers.is_worth_keeping().then(|| (self.viewers.tabs.clone(), self.viewers.active));
            let beside = (!self.viewers.beside.is_empty()).then(|| self.viewers.beside.clone());
            (views, beside)
        } else {
            let views = thread.as_ref().and_then(|id| self.stored.views.get(id).cloned());
            let beside = thread.as_ref().and_then(|id| self.stored.beside.get(id).cloned());
            (views, beside)
        };
        let terminals = thread.as_ref().and_then(|id| self.stored.terminals.get(id).cloned());
        let mut browser_tabs = Vec::new();
        if let Some(thread_id) = &thread {
            for id in &self.browser.order {
                if let Some(btab) = self.browser.tabs.get(id)
                    && btab.thread.as_deref() == Some(thread_id.as_str())
                {
                    browser_tabs.push((
                        id.clone(),
                        KeptTab { url: btab.url.clone(), title: btab.title.clone(), profile: btab.profile.clone() },
                    ));
                }
            }
        }
        let browser_open = !browser_tabs.is_empty() && self.browser.open;
        if copy {
            let mut copy_tab = tab.clone();
            copy_tab.id = crate::app::new_id();
            return Some(TabTransfer {
                tab: copy_tab,
                place,
                views,
                beside,
                terminals,
                browser_tabs,
                browser_open,
                ..TabTransfer::default()
            });
        }
        let drafts = take_matching(&mut self.stored.drafts, &tab);
        let replies = take_matching(&mut self.stored.replies, &tab);
        let editing = take_matching(&mut self.stored.editing, &tab);
        let answers = take_matching(&mut self.stored.answers, &tab);
        let restoring = take_matching(&mut self.stored.restoring, &tab);
        let models = take_matching(&mut self.composer.models, &tab);
        let modes = take_matching(&mut self.composer.modes, &tab);
        let worktrees = take_matching(&mut self.composer.worktrees, &tab);
        let folders = take_matching(&mut self.composer.folders, &tab);
        let mut records = BTreeMap::new();
        for text in drafts.values().chain(editing.values().map(|e| &e.before)) {
            for (id, record) in self.stored.named_in(text) {
                records.insert(id, record);
            }
        }
        let mut attachments = BTreeMap::new();
        let mut att_keys: Vec<String> = drafts.keys().cloned().collect();
        if tab.is_distinct() {
            att_keys.push(format!("tab:{}:new", tab.id));
            if let Some(t) = &thread {
                att_keys.push(format!("tab:{}:{t}", tab.id));
            }
        } else {
            att_keys.push(format!("new:{}", tab.project));
            if let Some(t) = &thread {
                att_keys.push(t.clone());
            }
        }
        for key in att_keys {
            let taken = self.attachments.take(&key);
            if !taken.is_empty() {
                attachments.entry(key).or_insert_with(Vec::new).extend(taken);
            }
        }
        self.stored.tabs.remove(index);
        if is_active {
            let next =
                self.stored.tabs.get(index.min(self.stored.tabs.len().saturating_sub(1))).map(|tab| tab.id.clone());
            let choosing = self.choosing;
            self.show_tab(next);
            self.choosing = choosing;
        }
        Some(TabTransfer {
            tab,
            drafts,
            replies,
            editing,
            answers,
            restoring,
            records,
            attachments,
            models,
            modes,
            worktrees,
            folders,
            place,
            views,
            beside,
            terminals,
            browser_tabs,
            browser_open,
        })
    }

    /// Inserts a transferred project tab into this window at `insert_at` (or the end), preserving all of its
    /// drafts, attachments, scroll position, views, browser pages and terminal layout, and activates it.
    pub fn apply_tab_transfer(&mut self, mut transfer: TabTransfer, insert_at: Option<usize>) {
        let old_tab = transfer.tab.clone();
        let rekeyed = if self.stored.tab(&transfer.tab.id).is_some() {
            let fresh = crate::app::new_id();
            transfer.tab.id.clone_from(&fresh);
            Some(fresh)
        } else {
            None
        };
        let map_key = |key: String| match &rekeyed {
            Some(fresh) => rekey_for_distinct(&old_tab, fresh, &key),
            None => key,
        };
        self.stored.records.extend(transfer.records);
        for (key, text) in transfer.drafts {
            self.stored.put_text(&map_key(key), &text);
        }
        for (key, reply) in transfer.replies {
            self.stored.replies.entry(map_key(key)).or_insert(reply);
        }
        for (key, editing) in transfer.editing {
            self.stored.editing.entry(map_key(key)).or_insert(editing);
        }
        for (key, answers) in transfer.answers {
            self.stored.answers.entry(map_key(key)).or_insert(answers);
        }
        for (key, files) in transfer.restoring {
            self.stored.restoring.entry(map_key(key)).or_default().extend(files);
        }
        for (key, files) in transfer.attachments {
            self.take_files_over(&map_key(key), files);
        }
        for (key, model) in transfer.models {
            self.composer.models.insert(map_key(key), model);
        }
        for (key, mode) in transfer.modes {
            self.composer.modes.insert(map_key(key), mode);
        }
        for (key, worktree) in transfer.worktrees {
            self.composer.worktrees.insert(map_key(key), worktree);
        }
        for (key, folder) in transfer.folders {
            self.composer.folders.insert(map_key(key), folder);
        }
        if let Some(thread) = &transfer.tab.thread {
            if let Some(place) = transfer.place {
                self.places.insert(thread.clone(), place);
            }
            if let Some(views) = transfer.views {
                self.stored.views.insert(thread.clone(), views);
                self.other_viewers.remove(thread);
            }
            if let Some(beside) = transfer.beside {
                self.stored.beside.insert(thread.clone(), beside);
            }
            if let Some(terminals) = transfer.terminals {
                self.stored.terminals.insert(thread.clone(), terminals);
            }
        }
        if !transfer.browser_tabs.is_empty() {
            for (id, kept) in transfer.browser_tabs {
                let target_id = if self.browser.tabs.contains_key(&id) { crate::app::new_id() } else { id };
                self.stored.browser.tabs.insert(target_id.clone(), kept);
                if !self.stored.browser.order.contains(&target_id) {
                    self.stored.browser.order.push(target_id);
                }
            }
            if transfer.browser_open {
                self.stored.browser.open = true;
            }
            self.bring_page_tabs();
        }
        let tab_id = transfer.tab.id.clone();
        let project = transfer.tab.project.clone();
        let place = insert_at.unwrap_or(self.stored.tabs.len()).min(self.stored.tabs.len());
        self.stored.tabs.insert(place, transfer.tab);
        self.stored.used.insert(project, self.now);
        self.show_tab(Some(tab_id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_testing_works_across_monitors_with_different_dpi_scales() {
        let mut cross = CrossDrag::default();
        let first = ViewportId::ROOT;
        let second = ViewportId::from_hash_of(("window", 1u64));
        // Monitor 1 at 100% (ppp = 1.0): 0..1920
        cross.windows.insert(
            first,
            WindowMetrics {
                strip_phys: Rect::from_min_size(pos2(0.0, 0.0), vec2(80.0, 800.0)),
                across: false,
                ppp: 1.0,
                tab_centers_phys: vec![150.0, 210.0],
                minimized: false,
            },
        );
        // Monitor 2 at 150% (ppp = 1.5) starting at physical X = 1920
        cross.windows.insert(
            second,
            WindowMetrics {
                strip_phys: Rect::from_min_size(pos2(1920.0, 0.0), vec2(120.0, 1200.0)),
                across: false,
                ppp: 1.5,
                tab_centers_phys: vec![200.0, 290.0, 380.0],
                minimized: false,
            },
        );
        // Dragging from first window to the projects of the second one
        assert_eq!(cross.find_target(first, pos2(1980.0, 240.0)), Some((second, 1)));
        assert_eq!(cross.find_target(first, pos2(1980.0, 900.0)), Some((second, 3)));
        assert_eq!(cross.find_target(first, pos2(1980.0, 30.0)), Some((second, 0)));
        // Beside them there is no merge target (would detach)
        assert_eq!(cross.find_target(first, pos2(2400.0, 200.0)), None);
        // Never targets the source window itself
        assert_eq!(cross.find_target(first, pos2(20.0, 200.0)), None);
        // With the projects at its upper edge
        let metrics = cross.windows.get_mut(&second).unwrap();
        metrics.strip_phys = Rect::from_min_size(pos2(1920.0, 0.0), vec2(1800.0, 69.0));
        metrics.across = true;
        metrics.tab_centers_phys = vec![2200.0, 2400.0];
        assert_eq!(cross.find_target(first, pos2(2300.0, 40.0)), Some((second, 1)));
        assert_eq!(cross.find_target(first, pos2(2300.0, 400.0)), None);
        cross.windows.get_mut(&second).unwrap().across = false;
        cross.windows.get_mut(&second).unwrap().strip_phys.max.y = 1200.0;
        // Minimized window is skipped
        cross.windows.get_mut(&second).unwrap().minimized = true;
        assert_eq!(cross.find_target(first, pos2(1980.0, 240.0)), None);
    }
}
