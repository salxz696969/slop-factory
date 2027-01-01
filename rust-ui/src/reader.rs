//! For screen readers, such as VoiceOver and Narrator: every button says its name, and the words on the screen can be
//! read. It costs a little with each picture, so a person turns it on in the settings.
//!
//! Most of what is drawn here is painted by hand, and egui knows only where one can click. The names come from the hint
//! of a button, or else from the words that were painted inside it.

use crate::select::{self, Words};
use eframe::egui::accesskit::{Action, Node, NodeId, Rect as Area, Role};
use eframe::egui::{Context, FullOutput, Id, Plugin, Rect, Response, WidgetText};
use std::collections::HashSet;

/// Whether the person wants it. The same for all windows.
fn wanted() -> Id {
    Id::unique("for a screen reader")
}

pub fn is_on(ctx: &Context) -> bool {
    ctx.data(|data| data.get_temp(wanted())).unwrap_or(false)
}

/// From any window. The first one keeps it, see `follow`.
pub fn choose(ctx: &Context, on: bool) {
    ctx.data_mut(|data| data.insert_temp(wanted().with("chosen"), on));
}

/// What was chosen since the last picture.
pub fn chosen(ctx: &Context) -> Option<bool> {
    ctx.data_mut(|data| data.remove_temp(wanted().with("chosen")))
}

/// Before the first window is drawn. A screen reader that runs asks egui for this by itself, also when it is off here.
pub fn follow(ctx: &Context, on: bool) {
    if on {
        ctx.enable_accesskit();
    } else {
        ctx.disable_accesskit();
    }
    if is_on(ctx) != on {
        ctx.data_mut(|data| data.insert_temp(wanted(), on));
        if on {
            ctx.add_plugin(Reader);
        }
    }
}

/// Gives a thing that can be clicked its name, when it has none.
pub fn name(response: &Response, words: &str) {
    if !words.is_empty() && is_on(&response.ctx) {
        response.ctx.accesskit_node_builder(response.id, |node| {
            if node.label().is_none() {
                node.set_label(words);
            }
        });
    }
}

/// Words that can be marked with the mouse are no button.
pub fn words(response: &Response, words: &str) {
    if is_on(&response.ctx) {
        response.ctx.accesskit_node_builder(response.id, |node| {
            node.set_role(Role::Label);
            node.set_value(plain(words));
        });
    }
}

/// Without the signs that are icons.
pub fn plain(text: &str) -> String {
    let plain: String = text.chars().filter(|sign| !matches!(sign, '\u{e000}'..='\u{f8ff}')).collect();
    plain.trim().to_owned()
}

pub trait Hint {
    /// Words that stand beside the mouse, and that a screen reader says.
    fn hint(self, words: impl Into<WidgetText>) -> Self;
}

impl Hint for Response {
    fn hint(self, words: impl Into<WidgetText>) -> Self {
        let words = words.into();
        name(&self, words.text());
        self.on_hover_text(words)
    }
}

struct Reader;

impl Plugin for Reader {
    fn debug_name(&self) -> &'static str {
        "Reader"
    }

    fn output_hook(&mut self, ctx: &Context, output: &mut FullOutput) {
        if !is_on(ctx) {
            return;
        }
        let Some(tree) = &mut output.platform_output.accesskit_update else { return };
        let words = select::readable(&output.shapes);
        // What is scrolled away is not painted, so nothing could be said about it.
        let away: HashSet<NodeId> = ctx.viewport(|window| {
            let all = window.prev_pass.widgets.layers().flat_map(|(_, all)| all);
            let away = all.filter(|widget| !widget.interact_rect.is_positive());
            away.map(|widget| widget.id.accesskit_id()).collect()
        });
        for (_, node) in tree.nodes.iter_mut().filter(|(id, _)| away.contains(id)) {
            node.set_hidden();
        }
        describe(&mut tree.nodes, &words);
    }
}

fn area(node: &Node) -> Option<Rect> {
    let Area { x0, y0, x1, y1 } = node.bounds()?;
    let place = [x0, y0, x1, y1].map(|side| side as f32);
    Some(Rect::from_x_y_ranges(place[0]..=place[2], place[1]..=place[3]))
}

fn is_field(node: &Node) -> bool {
    matches!(node.role(), Role::TextInput | Role::MultilineTextInput)
}

/// The words that an empty field shows, or else those at its left or above it.
fn name_of_field(place: Rect, typed: &str, words: &[Words]) -> Option<String> {
    let mut near: Vec<_> = words
        .iter()
        .filter_map(|words| {
            let (rect, said) = (words.rect(), words.said()?);
            let inside = place.contains(rect.center());
            let left = place.y_range().contains(rect.center().y) && rect.right() <= place.left() + 8.0;
            let above =
                rect.bottom() <= place.top() + 4.0 && rect.left() < place.right() && rect.right() > place.left();
            let far = match (inside, left, above) {
                (true, ..) if typed.is_empty() => 0.0,
                (false, true, _) => 1.0 + place.left() - rect.right(),
                (false, _, true) => 1.0 + place.top() - rect.bottom(),
                _ => return None,
            };
            Some((far, said))
        })
        .collect();
    near.sort_by(|(one, _), (other, _)| one.total_cmp(other));
    near.into_iter().next().map(|(_, said)| said)
}

/// Gives nameless buttons the words inside them, and adds the words that belong to no button.
fn describe(nodes: &mut Vec<(NodeId, Node)>, words: &[Words]) {
    let mut used = vec![false; words.len()];
    let mut buttons: Vec<_> = nodes
        .iter_mut()
        .filter(|(_, node)| !node.is_hidden() && node.role() != Role::Label)
        .filter(|(_, node)| node.supports_action(Action::Click) || is_field(node))
        .filter_map(|(_, node)| Some((area(node)?, node)))
        .collect();
    // A small button on a large one keeps its words.
    buttons.sort_by(|(one, _), (other, _)| one.area().total_cmp(&other.area()));
    let mut taken = Vec::new();
    for (place, node) in buttons {
        let inside = words.iter().enumerate().filter(|(at, _)| !used[*at]);
        let inside: Vec<_> = inside.filter(|(_, words)| place.expand(1.0).contains(words.rect().center())).collect();
        let said: Vec<_> = inside.iter().filter_map(|(_, words)| words.said()).collect();
        // A whole page can take clicks too. Its words are to be read one by one.
        if !is_field(node) && said.iter().map(String::len).sum::<usize>() > 300 {
            continue;
        }
        for (at, _) in inside {
            used[at] = true;
        }
        taken.push(place);
        if node.role() == Role::Unknown {
            node.set_role(Role::Button);
        }
        if node.label().is_none() && !is_field(node) && !said.is_empty() {
            node.set_label(said.join(", "));
        }
    }
    for (_, node) in nodes.iter_mut().filter(|(_, node)| is_field(node) && node.label().is_none()) {
        if let Some(name) = area(node).and_then(|place| name_of_field(place, node.value().unwrap_or_default(), words)) {
            node.set_label(name);
        }
    }
    // Words that are there already, as something that can be marked.
    for (_, node) in nodes.iter_mut().filter(|(_, node)| node.role() == Role::Label && !node.is_hidden()) {
        let Some(place) = area(node) else { continue };
        if taken.iter().any(|button| button.expand(1.0).contains(place.center())) {
            node.set_hidden();
        }
        for (at, _) in words.iter().enumerate().filter(|(_, words)| place.expand(1.0).contains(words.rect().center())) {
            used[at] = true;
        }
    }
    let mut known: HashSet<NodeId> = nodes.iter().map(|(id, _)| *id).collect();
    let mut added = Vec::new();
    for (at, words) in words.iter().enumerate().filter(|(at, _)| !used[*at]) {
        let Some(said) = words.said() else { continue };
        let place = words.rect();
        let id = Id::unique(("words", said.as_str(), place.left() as i32, at)).accesskit_id();
        if !known.insert(id) {
            continue;
        }
        let mut node = Node::new(Role::Label);
        node.set_value(said);
        node.set_bounds(Area {
            x0: place.left().into(),
            y0: place.top().into(),
            x1: place.right().into(),
            y1: place.bottom().into(),
        });
        added.push((id, node));
    }
    if let Some((_, root)) = nodes.iter_mut().find(|(_, node)| node.role() == Role::Window) {
        added.iter().for_each(|(id, _)| root.push_child(*id));
        nodes.extend(added);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{RawInput, Sense, pos2, vec2};

    #[test]
    fn a_painted_button_has_a_name_and_words_can_be_read() {
        let ctx = Context::default();
        crate::theme::install(&ctx);
        let picture = |on: bool| {
            follow(&ctx, on);
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0))),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let look = crate::theme::sm(crate::theme::text());
                let send = Rect::from_min_size(pos2(10.0, 10.0), vec2(100.0, 30.0));
                ui.interact(send, Id::unique("send"), Sense::click());
                look.label(ui, send.min + vec2(20.0, 6.0), "Send it");
                let bare = send.translate(vec2(200.0, 0.0));
                ui.interact(bare, Id::unique("bare"), Sense::click()).hint("Settings");
                look.label(ui, pos2(10.0, 200.0), "All tests pass");
            });
            output.textures_delta.clear();
            output.platform_output.accesskit_update.take()
        };
        assert!(picture(false).is_none());
        picture(true);
        let tree = picture(true).expect("a tree");
        let of = |id: Id| tree.nodes.iter().find(|(node, _)| *node == id.accesskit_id()).map(|(_, node)| node).unwrap();
        for (id, name) in [("send", "Send it"), ("bare", "Settings")] {
            assert_eq!((of(Id::unique(id)).role(), of(Id::unique(id)).label()), (Role::Button, Some(name)));
        }
        let read: Vec<_> =
            tree.nodes.iter().filter(|(_, node)| node.role() == Role::Label && !node.is_hidden()).collect();
        assert_eq!(read.len(), 1, "the words of a button are not read twice");
        assert_eq!(read[0].1.value(), Some("All tests pass"));
        let root = tree.nodes.iter().find(|(_, node)| node.role() == Role::Window).unwrap();
        assert!(
            root.1.children().contains(&read[0].0)
                || tree.nodes.iter().any(|(_, it)| it.children().contains(&read[0].0))
        );
        assert!(picture(false).is_none());
    }

    /// Icons without words, by where they stand, so that a new one gets a hint too.
    #[test]
    fn every_button_of_the_window_has_a_name() {
        use crate::pages::Part;
        let (mut app, _wire) = crate::app::fake::window();
        let ctx = app.ctx.clone();
        crate::theme::install(&ctx);
        let mut nameless = Vec::new();
        for part in [
            None,
            Some(Part::Providers),
            Some(Part::General),
            Some(Part::Appearance),
            Some(Part::Shortcuts),
            Some(Part::Advanced),
        ] {
            if let Some(part) = part {
                app.open_part(part);
            }
            for turn in 0..4 {
                follow(&ctx, true);
                let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 900.0)));
                let mut output = ctx.run_ui(RawInput { screen_rect, ..Default::default() }, |ui| app.window(ui));
                output.textures_delta.clear();
                let tree = output.platform_output.accesskit_update.take();
                if turn < 3 {
                    continue;
                }
                for (_, node) in tree.expect("a tree").nodes {
                    let place = area(&node).unwrap_or(Rect::ZERO);
                    // Grounds that only take a click away from something else say nothing.
                    let small = place.width().min(place.height()) < 60.0;
                    let bar = matches!(node.role(), Role::ScrollBar | Role::Label) || node.is_hidden();
                    if !bar
                        && node.supports_action(Action::Click)
                        && node.label().is_none()
                        && small
                        && place.is_positive()
                    {
                        nameless.push(format!("{part:?} {:?} {place:?}", node.role()));
                    }
                }
            }
        }
        assert!(nameless.is_empty(), "{}", nameless.join("\n"));
    }
}
