//! Every action of the app that has a name: its group, its usual keys and where they work. The command menu, the page
//! "Shortcuts" of the settings and the keys themselves all come from this one table, so a new action belongs here.

use crate::app::App;
use crate::model::{Group, Thread};
use crate::theme::{Icon, icons};
use crate::viewers::View;

/// The groups, as the menu and the settings show them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Threads,
    Thread,
    Message,
    Views,
    Page,
    Terminal,
    Files,
    Projects,
    App,
    Usage,
}

impl Part {
    pub const ALL: [Part; 10] = [
        Part::Threads,
        Part::Thread,
        Part::Message,
        Part::Views,
        Part::Page,
        Part::Terminal,
        Part::Files,
        Part::Projects,
        Part::App,
        Part::Usage,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Part::Threads => "Threads",
            Part::Thread => "Open thread",
            Part::Message => "Message",
            Part::Views => "Beside the chat",
            Part::Page => "Browser page",
            Part::Terminal => "Terminal",
            Part::Files => "Files",
            Part::Projects => "Projects and windows",
            Part::App => "App",
            Part::Usage => "Usage page",
        }
    }

    /// Where keys work that somebody gives to an action without usual ones.
    pub fn when(self) -> &'static str {
        match self {
            Part::Page => "previewFocus",
            Part::Terminal => "terminalFocus",
            Part::Usage => "usagePageOpen",
            _ => HERE,
        }
    }
}

pub struct Action {
    pub id: &'static str,
    pub part: Part,
    pub name: &'static str,
    pub icon: Icon,
    /// More words that find it.
    pub words: &'static str,
    /// The usual keys, and the condition under which they work.
    pub keys: &'static [(&'static str, &'static str)],
}

type Keys = &'static [(&'static str, &'static str)];

const fn action(
    id: &'static str,
    part: Part,
    name: &'static str,
    icon: Icon,
    words: &'static str,
    keys: Keys,
) -> Action {
    Action { id, part, name, icon, words, keys }
}

/// Everywhere but in a terminal, which has keys of its own.
const HERE: &str = "!terminalFocus";
const PAGE: &str = "previewFocus";
const NO_PAGE: &str = "!previewFocus";
const IN_TERMINAL: &str = "terminalFocus";
const IN_FILES: &str = "filesFocus";
const USAGE: &str = "usagePageOpen";
/// Outside a terminal and a page, which both have these keys for themselves.
const OUTSIDE_PAGE: &str = "!terminalFocus && !previewFocus";
/// On a Mac Option with an arrow goes from word to word in text.
const VISITS: &str = if crate::keys::MAC { "!terminalFocus && !previewFocus && !editableFocus" } else { OUTSIDE_PAGE };
/// So these are the keys that also work while one writes, as in Safari and Finder.
const BACK: &[(&str, &str)] = if crate::keys::MAC {
    &[("alt+arrowleft", VISITS), ("ctrl+[", OUTSIDE_PAGE)]
} else {
    &[("alt+arrowleft", VISITS)]
};
const FORWARD: &[(&str, &str)] = if crate::keys::MAC {
    &[("alt+arrowright", VISITS), ("ctrl+]", OUTSIDE_PAGE)]
} else {
    &[("alt+arrowright", VISITS)]
};

use Part::{App as Whole, Files, Message, Page, Projects, Terminal, Thread as Open, Threads, Usage, Views};
use icons::*;

pub const ACTIONS: &[Action] = &[
    action("chat.new", Threads, "New thread", SQUARE_PEN, "create chat draft", &[("ctrl+n", HERE)]),
    action("chat.newIn", Threads, "New thread in...", SQUARE_PEN, "project pick choose select", &[]),
    action(
        "chat.newWithoutProject",
        Threads,
        "New thread in Home",
        MESSAGE_SQUARE_DASHED,
        "no project without none laptop computer chat",
        &[("ctrl+alt+n", HERE)],
    ),
    action("thread.next", Threads, "Next thread", HISTORY, "switch list last recent", &[("ctrl+tab", "!filesFocus")]),
    action("thread.previous", Threads, "Previous thread", HISTORY, "switch list", &[("ctrl+shift+tab", "!filesFocus")]),
    action(FIRST[0].0, Threads, "First thread of Recently done", CIRCLE_CHECK, "group top open", &[("alt+1", "")]),
    action(FIRST[1].0, Threads, "First thread of Needs my input", BOT, "group top open", &[("alt+2", "")]),
    action(FIRST[2].0, Threads, "First thread of Working", LOADER, "group top open", &[("alt+3", "")]),
    action(FIRST[3].0, Threads, "First thread of Archive", ARCHIVE, "group top open", &[("alt+4", "")]),
    action("navigation.back", Threads, "Back to the thread before", ARROW_LEFT, "history visited", BACK),
    action("navigation.forward", Threads, "Forward to the next visited thread", ARROW_RIGHT, "history", FORWARD),
    action(
        "thread.undo",
        Threads,
        "Take back the last move to Archive",
        UNDO_2,
        "undo discard draft list",
        &[("ctrl+z", "!terminalFocus && !editableFocus")],
    ),
    action("sidebar.toggle", Threads, "Show or hide the thread list", PANEL_LEFT_CLOSE, "sidebar", &[("ctrl+b", "")]),
    action(
        "chat.find",
        Open,
        "Find in thread",
        TEXT_SEARCH,
        "search words messages plans",
        &[("ctrl+f", "!terminalFocus && !previewFocus")],
    ),
    action("threadSearch.focus", Threads, "Search threads", SEARCH, "sidebar find", &[("ctrl+e", HERE)]),
    action("thread.copyReference", Open, "Copy link", LINK, "thread reference", &[("ctrl+shift+c", HERE)]),
    action("thread.copyId", Open, "Copy thread ID", HASH, "copy other", &[]),
    action("thread.copyBranch", Open, "Copy branch", GIT_BRANCH, "copy other git", &[]),
    action("thread.copyPath", Open, "Copy path", FOLDER, "copy other folder", &[("alt+shift+c", HERE)]),
    action("thread.newBeside", Open, "New thread on this branch", MESSAGE_SQUARE_PLUS, "worktree folder", &[]),
    action("thread.export", Open, "Save the chat as a file", DOWNLOAD, "thread export markdown text download", &[]),
    action("thread.pin", Open, "Pin or unpin", PIN, "thread keep top", &[("ctrl+alt+p", HERE)]),
    action(
        "thread.settle",
        Open,
        "Move to Archive or take out",
        ARCHIVE,
        "settle done thread",
        &[("ctrl+shift+s", HERE)],
    ),
    action("thread.toggleRead", Open, "Mark unread", MAIL_OPEN, "thread", &[("ctrl+alt+u", HERE)]),
    action(
        "thread.rename",
        Open,
        "Rename...",
        PENCIL,
        "title name change",
        &[("f2", "!terminalFocus && !previewFocus && !otherFieldFocus")],
    ),
    action("thread.regenerateTitle", Open, "New title", REFRESH_CW, "regenerate name again", &[]),
    action(
        "thread.move",
        Open,
        "Move to project...",
        FOLDER,
        "thread folder workspace change",
        &[("ctrl+alt+m", HERE)],
    ),
    action(
        "thread.restart",
        Open,
        "Restart agent",
        ROTATE_CCW,
        "reset reload session skills plugins mcp",
        &[("ctrl+shift+f5", HERE)],
    ),
    action(
        "thread.stop",
        Open,
        "Stop the reply",
        CIRCLE_STOP,
        "agent cancel interrupt end",
        &[("ctrl+.", "!terminalFocus && !previewFocus && composerEmpty && !otherFieldFocus")],
    ),
    action("thread.delete", Open, "Delete thread...", TRASH_2, "remove clear", &[("ctrl+alt+backspace", HERE)]),
    action(
        crate::to_box::COMMAND,
        Message,
        "Write in the main chat",
        MESSAGE_SQUARE,
        "type focus message box composer keyboard cursor",
        &[("alt+c", "")],
    ),
    action(
        "modelPicker.toggle",
        Message,
        "Choose the model",
        BOT,
        "account agent claude codex list",
        &[("ctrl+shift+m", HERE)],
    ),
    action("composer.effort", Message, "Choose the effort", GAUGE, "thinking reasoning model", &[]),
    action(
        "composer.decreaseEffort",
        Message,
        "Less effort",
        CHEVRON_DOWN,
        "decrease thinking lower",
        &[("ctrl+shift+,", HERE)],
    ),
    action(
        "composer.increaseEffort",
        Message,
        "More effort",
        CHEVRON_UP,
        "increase thinking higher",
        &[("ctrl+shift+.", HERE)],
    ),
    action(
        "composer.mode",
        Message,
        "Choose what the agent may do",
        SHIELD,
        "access mode permission plan",
        &[("ctrl+shift+a", HERE)],
    ),
    action(
        "composer.context",
        Message,
        "Change the context window",
        GAUGE,
        "size tokens memory summarize compact limit",
        &[("ctrl+alt+c", HERE)],
    ),
    action("composer.compact", Message, "Compact the chat", GAUGE, "summarize context tokens shorter", &[]),
    action(
        "composer.workspace",
        Message,
        "Choose the folder of a new thread",
        FOLDER_GIT_2,
        "worktree checkout",
        &[("ctrl+shift+x", HERE)],
    ),
    action(
        "composer.branch",
        Message,
        "Choose the branch of a new thread",
        GIT_BRANCH,
        "git",
        &[("ctrl+shift+g", HERE)],
    ),
    action(
        crate::dictation::COMMAND,
        Message,
        "Write by voice",
        MIC,
        "dictate speech microphone talk speak",
        &[("ctrl+shift+y", HERE)],
    ),
    action("composer.attach", Message, "Attach files", PAPERCLIP, "picture image upload add", &[("ctrl+u", HERE)]),
    action(
        "thread.steerQueuedMessage",
        Message,
        "Send the waiting message now",
        ZAP,
        "queue steer first read",
        &[("ctrl+shift+enter", HERE)],
    ),
    action(
        "thread.editQueuedMessage",
        Message,
        "Change the last waiting message",
        PENCIL,
        "queue edit",
        &[("alt+arrowup", HERE)],
    ),
    action(
        "thread.cancelQueuedMessage",
        Message,
        "Remove the last waiting message",
        X,
        "queue cancel delete",
        &[("ctrl+shift+backspace", HERE)],
    ),
    action("thread.approve", Message, "Approve the request", CHECK, "permission allow accept", &[("alt+y", HERE)]),
    action("thread.decline", Message, "Decline the request", X, "permission deny reject", &[("alt+d", HERE)]),
    action("layout.chat", Views, "Show the chat", MESSAGE_SQUARE, "main back views", &[("alt+shift+1", "")]),
    action(
        "preview.toggle",
        Views,
        "Browser",
        GLOBE,
        "web page show hide view",
        &[("ctrl+shift+j", ""), ("alt+shift+2", "")],
    ),
    action(
        FOCUS_PAGE,
        Views,
        "Switch focus between browser and chat",
        GLOBE,
        "browser focus keyboard leave enter keys",
        &[("f6", "")],
    ),
    action(
        "layout.files",
        Views,
        "Files",
        FOLDER,
        "tree show hide view",
        &[("ctrl+shift+e", HERE), ("alt+shift+3", "")],
    ),
    action(
        "diff.toggle",
        Views,
        "Changes",
        FILE_DIFF,
        "diff git review show hide view",
        &[("ctrl+d", "!terminalFocus && !fileEditorFocus"), ("alt+shift+4", "")],
    ),
    action(
        "repo.toggle",
        Views,
        "Repo",
        GIT_BRANCH,
        "git github gitlab gitea forgejo kanban board pr issues ci settings view",
        &[("alt+shift+5", "")],
    ),
    action(
        "side.toggle",
        Views,
        "Side chat",
        MESSAGES_SQUARE,
        "beside question btw show hide",
        &[("ctrl+alt+i", HERE)],
    ),
    action(
        crate::floating::COMMAND,
        Views,
        "Floating chat",
        PICTURE_IN_PICTURE_2,
        "float side small panel aside back over window new",
        &[("alt+f", "")],
    ),
    action(
        "rightPanel.toggle",
        Views,
        "Show or hide the views",
        PANEL_RIGHT,
        "panel beside right",
        &[("ctrl+alt+b", "")],
    ),
    action(
        "rightPanel.toggleMaximized",
        Views,
        "Views as wide as the window",
        MAXIMIZE_2,
        "full screen panel",
        &[("alt+0", ""), ("ctrl+alt+e", "")],
    ),
    action("rightPanel.close", Views, "Close the view in front", X, "tab panel", &[("ctrl+w", HERE)]),
    action(
        "view.reopenClosed",
        Views,
        "Open the last closed view again",
        REDO_2,
        "tab undo reopen",
        &[("ctrl+shift+t", "")],
    ),
    action(
        "layout.chatWider",
        Views,
        "Make the chat wider",
        ARROW_LEFT,
        "size width larger",
        &[("ctrl+alt+arrowleft", "")],
    ),
    action(
        "layout.chatNarrower",
        Views,
        "Make the chat narrower",
        ARROW_RIGHT,
        "size width smaller",
        &[("ctrl+alt+arrowright", "")],
    ),
    action("preview.back", Page, "Go back one page", ARROW_LEFT, "browser history", &[("alt+arrowleft", PAGE)]),
    action("preview.forward", Page, "Go forward one page", ARROW_RIGHT, "browser history", &[("alt+arrowright", PAGE)]),
    action("preview.focusUrl", Page, "Go to the address field", GLOBE, "url browser", &[("ctrl+l", PAGE)]),
    action("preview.find", Page, "Find on the page", TEXT_SEARCH, "search words browser", &[("ctrl+f", PAGE)]),
    action(
        "preview.refresh",
        Page,
        "Load the page again",
        REFRESH_CW,
        "reload refresh browser",
        &[("ctrl+r", PAGE), ("f5", PAGE)],
    ),
    action(
        "preview.hardReload",
        Page,
        "Load the page without what is kept",
        REFRESH_CW,
        "hard reload cache",
        &[("ctrl+f5", PAGE), ("ctrl+shift+r", PAGE)],
    ),
    action("preview.zoomIn", Page, "Zoom in on the page", SEARCH, "larger browser", &[("ctrl++", PAGE)]),
    action("preview.zoomOut", Page, "Zoom out of the page", SEARCH, "smaller browser", &[("ctrl+-", PAGE)]),
    action("preview.resetZoom", Page, "Reset the zoom of the page", SEARCH, "100 percent browser", &[("ctrl+0", PAGE)]),
    action(
        "terminal.toggle",
        Terminal,
        "Show or hide the terminal",
        SQUARE_TERMINAL,
        "shell console",
        &[("ctrl+j", ""), ("ctrl+`", "")],
    ),
    action("terminal.new", Terminal, "New terminal", PLUS, "shell console", &[("ctrl+n", IN_TERMINAL)]),
    action(
        "terminal.split",
        Terminal,
        "Split side by side",
        SQUARE_SPLIT_HORIZONTAL,
        "terminal horizontal",
        &[("ctrl+d", IN_TERMINAL)],
    ),
    action(
        "terminal.splitVertical",
        Terminal,
        "Split one over the other",
        SQUARE_SPLIT_VERTICAL,
        "terminal",
        &[("ctrl+shift+d", IN_TERMINAL)],
    ),
    action("terminal.close", Terminal, "Close the terminal", TRASH_2, "shell end", &[("ctrl+w", IN_TERMINAL)]),
    action("terminal.previous", Terminal, "Previous terminal", ARROW_LEFT, "switch", &[("ctrl+alt+[", IN_TERMINAL)]),
    action("terminal.next", Terminal, "Next terminal", ARROW_RIGHT, "switch", &[("ctrl+alt+]", IN_TERMINAL)]),
    action(
        "layout.terminalTaller",
        Terminal,
        "Make the terminal taller",
        CHEVRON_UP,
        "size height larger",
        &[("ctrl+alt+arrowup", "")],
    ),
    action(
        "layout.terminalShorter",
        Terminal,
        "Make the terminal shorter",
        CHEVRON_DOWN,
        "size height smaller",
        &[("ctrl+alt+arrowdown", "")],
    ),
    action("filePicker.toggle", Files, "Go to file", FILE_SEARCH, "open find quick picker name", &[("ctrl+p", HERE)]),
    action(
        "projectSearch.toggle",
        Files,
        "Search in files",
        TEXT_SEARCH,
        "project contents find grep text words",
        &[("ctrl+shift+f", HERE)],
    ),
    action(
        "file.selectNext",
        Files,
        "Add next occurrence to selection",
        SEARCH,
        "select match multiple cursors edit",
        &[("ctrl+d", "fileEditorFocus && !terminalFocus")],
    ),
    action(
        "file.selectAllMatches",
        Files,
        "Select all occurrences",
        SEARCH,
        "match multiple cursors edit",
        &[("ctrl+shift+l", "fileEditorFocus && !terminalFocus")],
    ),
    action("file.next", Files, "Last used file", HISTORY, "switch tab recent", &[("ctrl+tab", IN_FILES)]),
    action("file.previous", Files, "Least used file", HISTORY, "switch tab recent", &[("ctrl+shift+tab", IN_FILES)]),
    action("file.right", Files, "File to the right", ARROW_RIGHT, "switch tab next", &[("ctrl+shift+]", IN_FILES)]),
    action("file.left", Files, "File to the left", ARROW_LEFT, "switch tab previous", &[("ctrl+shift+[", IN_FILES)]),
    action("file.save", Files, "Save the open file", SAVE, "write edit", &[("ctrl+s", HERE)]),
    action(
        "file.toggleWrap",
        Files,
        "Toggle word wrap",
        TEXT_WRAP,
        "line wrap long lines file diff",
        &[("alt+z", HERE)],
    ),
    action(
        "file.toggleTree",
        Files,
        "Show or hide the file tree",
        FOLDER_TREE,
        "explorer sidebar file diff",
        &[("ctrl+alt+f", HERE)],
    ),
    action(
        "file.togglePreview",
        Files,
        "Toggle markdown source",
        CODE_XML,
        "rendered preview editor markdown",
        &[("ctrl+shift+v", HERE)],
    ),
    action(
        "file.toggleSplitPreview",
        Files,
        "Toggle markdown live preview",
        COLUMNS_2,
        "split side by side markdown",
        &[("ctrl+alt+v", HERE)],
    ),
    action("file.copyContents", Files, "Copy file contents", COPY, "clipboard text file", &[("alt+shift+y", HERE)]),
    action(
        "file.refresh",
        Files,
        "Refresh files or changes",
        REFRESH_CW,
        "reload diff tree look again",
        &[("alt+r", HERE)],
    ),
    action(
        "diff.toggleSplit",
        Files,
        "Side by side or unified changes",
        COLUMNS_2,
        "diff split layout",
        &[("alt+s", HERE)],
    ),
    action(
        "diff.toggleWhitespace",
        Files,
        "Show or hide whitespace changes",
        PILCROW,
        "diff spaces",
        &[("alt+w", HERE)],
    ),
    action(
        "diff.toggleFoldAll",
        Files,
        "Open or close all changed files",
        CHEVRONS_UP_DOWN,
        "diff expand collapse folders",
        &[("alt+x", HERE)],
    ),
    action(
        "project.existing",
        Projects,
        "Open project...",
        FOLDER_OPEN,
        "existing recent switch tab",
        &[("ctrl+r", "!terminalFocus && !previewFocus")],
    ),
    action("project.folder", Projects, "Open a folder", FOLDER_PLUS, "project directory disk", &[("ctrl+o", HERE)]),
    action("project.new", Projects, "New project", FOLDER_GIT_2, "create empty repository repo git init", &[]),
    action(
        "project.add",
        Projects,
        "Add project",
        FOLDER_PLUS,
        "folder directory browse clone remote repository repo git url",
        &[],
    ),
    action("tab.new", Projects, "New tab", PLUS, "project choose open", &[("ctrl+t", "!previewFocus")]),
    action("tab.duplicate", Projects, "Duplicate tab", COPY, "project copy tab", &[]),
    action("project.next", Projects, "Next project tab", ARROW_RIGHT, "switch", &[("ctrl+pagedown", OUTSIDE_PAGE)]),
    action(
        "project.previous",
        Projects,
        "Previous project tab",
        ARROW_LEFT,
        "switch",
        &[("ctrl+pageup", OUTSIDE_PAGE)],
    ),
    action("project.close", Projects, "Close project tab", X, "", &[("ctrl+shift+w", "")]),
    action(
        crate::talk::COMMAND,
        Whole,
        "Live talk on or off",
        VOLUME_2,
        "voice speak read aloud sound mute",
        &[("ctrl+alt+t", "")],
    ),
    action(
        crate::outside::COMMAND,
        Whole,
        "Chats from outside on or off",
        FOLDER,
        "claude code codex copilot terminal sessions other show hide",
        &[],
    ),
    action("window.new", Projects, "New window", APP_WINDOW, "open another", &[("ctrl+shift+n", "")]),
    action("commandPalette.toggle", Whole, "Command menu", SEARCH, "palette actions find", &[("ctrl+shift+p", HERE)]),
    action("idea.write", Whole, "Write down an idea", LIGHTBULB, "note suggest feature wish", &[("alt+shift+n", "")]),
    action(
        "activity.open",
        Whole,
        "Activity and ideas",
        ACTIVITY,
        "history log time today week",
        &[("ctrl+alt+a", HERE)],
    ),
    action(
        "usage.open",
        Whole,
        "Usage",
        CHART_NO_AXES_COLUMN,
        "use tokens cost spend limits stats analytics",
        &[("ctrl+shift+u", HERE)],
    ),
    action(
        "look.open",
        Whole,
        "Look",
        PALETTE,
        "appearance theme themes colors dark light accent corners customize",
        &[],
    ),
    action("welcome.open", Whole, "Welcome", PLAY, "start begin first setup onboarding agents install", &[]),
    action("look.light", Whole, "Switch between light and dark", SUN, "look theme mode day night appearance", &[]),
    action("settings.open", Whole, "Settings", SETTINGS, "preferences configuration accounts", &[("ctrl+,", "")]),
    action(
        "shortcuts.open",
        Whole,
        "Change shortcuts",
        SETTINGS,
        "keys keybindings keyboard settings help",
        &[("?", "!editableFocus && !terminalFocus && !previewFocus")],
    ),
    action("upstream.open", Whole, "T3 Code updates", DOWNLOAD, "upstream release review rewrite rust queue news", &[]),
    action(
        "update.open",
        Whole,
        "Update Slop Factory",
        DOWNLOAD,
        "new version release check upgrade restart",
        &[("ctrl+alt+r", HERE)],
    ),
    action(
        "tips.toggle",
        Whole,
        "Turn tips on or off",
        LIGHTBULB,
        "hint suggest shortcut recommend line above message box show hide",
        &[],
    ),
    action(crate::zoom::IN, Whole, "Zoom in", SEARCH, "larger size scale text percent window", &[("ctrl++", NO_PAGE)]),
    action(
        crate::zoom::OUT,
        Whole,
        "Zoom out",
        SEARCH,
        "smaller size scale text percent window",
        &[("ctrl+-", NO_PAGE)],
    ),
    action(
        crate::zoom::RESET,
        Whole,
        "Reset the zoom",
        SEARCH,
        "100 size scale text percent window",
        &[("ctrl+0", NO_PAGE)],
    ),
    action("usage.limits", Usage, "Limits", GAUGE, "usage page", &[("l", USAGE)]),
    action("usage.cost", Usage, "Cost", CHART_NO_AXES_COLUMN, "usage page money spend", &[("c", USAGE)]),
    action("usage.tokens", Usage, "Tokens", CHART_NO_AXES_COLUMN, "usage page", &[("t", USAGE)]),
    action("usage.period.day", Usage, "The past 24 hours", CLOCK, "usage page period day", &[("ctrl+shift+1", USAGE)]),
    action("usage.period.week", Usage, "The past 7 days", CLOCK, "usage page period week", &[("ctrl+shift+2", USAGE)]),
    action(
        "usage.period.month",
        Usage,
        "The past 30 days",
        CLOCK,
        "usage page period month",
        &[("ctrl+shift+3", USAGE)],
    ),
    action(
        "usage.period.quarter",
        Usage,
        "The past 90 days",
        CLOCK,
        "usage page period quarter",
        &[("ctrl+shift+4", USAGE)],
    ),
    // Chrome's keys in a page. They come last, so that they win there over the keys of the app.
    action("preview.newTab", Page, "New browser tab", PLUS, "browser page chrome", &[("ctrl+t", PAGE)]),
    action(
        "preview.nextTab",
        Page,
        "Next browser tab",
        CHEVRON_RIGHT,
        "browser page switch",
        &[("ctrl+pagedown", PAGE)],
    ),
    action(
        "preview.previousTab",
        Page,
        "Previous browser tab",
        ARROW_LEFT,
        "browser page switch",
        &[("ctrl+pageup", PAGE)],
    ),
    // The page itself has Ctrl+P, F12 and Ctrl+Shift+I for these, as in Chrome.
    action("preview.print", Page, "Print the page", FILE_TEXT, "browser printer pdf ctrl+p", &[]),
    action("preview.devTools", Page, "Developer tools", CODE_XML, "browser inspect console f12", &[]),
    action(
        "preview.openOutside",
        Page,
        "Open the page in your own browser",
        EXTERNAL_LINK,
        "browser chrome edge system",
        &[],
    ),
];

/// Moves the keyboard into the page of the browser, or out of it to the message box.
pub const FOCUS_PAGE: &str = "preview.focusToggle";

/// The commands that open the first thread of a group.
pub const FIRST: [(&str, Group); 4] = [
    ("thread.first.done", Group::Done),
    ("thread.first.input", Group::Input),
    ("thread.first.working", Group::Working),
    ("thread.first.archive", Group::Archive),
];

/// Keys that nobody can change, and where they work.
pub const FIXED: [(&str, &str, &str); 15] = [
    ("Send the message", "Enter", "in the message box"),
    ("Begin a new line", "Shift+Enter", "in the message box"),
    ("Send it the other way: at once or after the reply", "Ctrl+Enter", "in the message box"),
    ("Send the waiting message now", "Ctrl+Enter", "in an empty message box"),
    ("Cancel editing a waiting message or replying", "Esc", "in the message box"),
    ("Bring back what you sent before", "Up, Down", "in an empty message box"),
    ("Choose an answer of a question", "Alt+1 to 9", "while an agent asks"),
    ("Close a menu or a dialog, or leave a field", "Esc", ""),
    ("Go to the next field or button", "Tab", ""),
    ("Go through a list", "Up, Down, Enter", "in menus and lists"),
    ("Copy, cut, paste, select all", "Ctrl+C, X, V, A", "in text"),
    ("Save a comment on a changed line", "Ctrl+Enter", "in the comment"),
    ("Add the folder that is shown", "Ctrl+Enter", "in the list of folders"),
    ("Open a view with its letter", "B, F, D, G, S", "in the empty panel beside the chat"),
    ("Move an account up or down", "Alt+Up, Alt+Down", "in the list of accounts"),
];

pub fn find(id: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|action| action.id == id)
}

/// What an action is called where nothing else says it better.
pub fn name_of(id: &str) -> Option<&'static str> {
    find(id).map(|action| action.name.trim_end_matches("..."))
}

impl App {
    /// The name of an action as things are now.
    pub fn action_name(&self, action: &Action) -> String {
        let thread = self.open_thread();
        let name = match action.id {
            FOCUS_PAGE if self.browser_focus_returns_to_chat() => "Switch focus to chat",
            FOCUS_PAGE => "Switch focus to browser",
            "thread.pin" if thread.is_some_and(|it| it.pinned_at.is_some()) => "Unpin",
            "thread.pin" if thread.is_some() => "Pin",
            "thread.settle" if thread.is_some_and(Thread::is_archived) => "Take out of Archive",
            "thread.settle" if thread.is_some() => "Move to Archive",
            "thread.newBeside" => {
                let branch = thread.and_then(|thread| self.branch_of(thread));
                return branch.map_or_else(|| action.name.to_owned(), |branch| format!("New thread on {branch}"));
            }
            "tips.toggle" => {
                if self.has_tips() {
                    "Turn tips off"
                } else {
                    "Turn tips on"
                }
            }
            crate::floating::COMMAND => self.float_words(),
            _ => action.name,
        };
        name.to_owned()
    }

    /// Why an action has nothing to do now, in a few words.
    pub fn why_not(&self, command: &str) -> Option<String> {
        let no = |cannot: bool, why: &str| cannot.then(|| why.to_owned());
        let thread = self.open_thread();
        let missing = no(thread.is_none(), "No thread is open");
        let page = || no(self.front_page().is_none(), "No page of the browser is open");
        let terminal = || no(!self.terminals.shown, "The terminal is closed");
        let views = || no(!(self.viewers.shown() || self.browser_shown()), "Nothing is open beside the chat");
        let new_only = || no(self.open.is_some(), "Only for a new thread");
        if let Some((_, group)) = FIRST.iter().find(|(id, _)| *id == command) {
            return no(self.listed(*group).is_empty(), &format!("No threads in {}", group.name()));
        }
        match command {
            "thread.next" | "thread.previous" => {
                let threads = self.threads_to_switch().len();
                no(threads == 0, "No other thread in the list")
            }
            "navigation.back" | "navigation.forward" => {
                let there = |id: &str| self.shell.threads.contains_key(id);
                let next = self.visited.next(command == "navigation.back", there);
                no(next.is_none(), "No thread was open there")
            }
            "thread.undo" => no(!self.undo.has_any(self.now), "Nothing to take back"),
            "thread.newBeside" | "thread.copyBranch" => {
                missing.or_else(|| no(thread.and_then(|it| self.branch_of(it)).is_none(), "The folder has no branch"))
            }
            "thread.toggleRead" => {
                missing.or_else(|| no(thread.is_some_and(|it| !it.can_be_unread()), "There is no reply to mark"))
            }
            "thread.move" => {
                missing.or_else(|| no(thread.is_some_and(|it| !it.can_move()), "Not while the thread works or asks"))
            }
            "thread.stop" => missing.or_else(|| no(!self.ui_busy(), "Nothing is running")),
            "thread.steerQueuedMessage" => {
                let none = self.conversation.queued().is_empty() && self.can_read_now().is_none();
                missing.or_else(|| no(none, "No message is waiting"))
            }
            "thread.editQueuedMessage" if self.has_text() => Some("Empty the message box first".into()),
            "thread.editQueuedMessage" | "thread.cancelQueuedMessage" => {
                missing.or_else(|| no(self.conversation.queued().is_empty(), "No message is waiting"))
            }
            "thread.approve" | "thread.decline" => missing.or_else(|| {
                let open = self.conversation.open_request().is_some_and(|request| request.kind != "user_input");
                no(!open, "No approval is open")
            }),
            "chat.find" | "side.toggle" => missing,
            crate::floating::COMMAND => missing.filter(|_| self.floats().is_none()),
            "composer.effort" | "composer.decreaseEffort" | "composer.increaseEffort" => {
                no(!self.has_effort(), "The model has no effort to choose")
            }
            "composer.compact" => no(!self.can_compact(), "There is nothing to compact"),
            "composer.workspace" | "composer.branch" => {
                new_only().or_else(|| no(!self.has_git(), "The project has no Git repository"))
            }
            "diff.toggle" | "repo.toggle" => no(self.view_folder().is_empty(), "No project is open"),
            "layout.files" | "filePicker.toggle" | "projectSearch.toggle" => {
                no(self.view_folder().is_empty(), "No project is open")
            }
            "file.selectNext" | "file.selectAllMatches" => no(!self.focused_editor(), "Focus a file editor"),
            "file.next" | "file.previous" | "file.right" | "file.left" => {
                no(self.open_files().len() < 2, "No other file is open")
            }
            "file.save" => no(!self.has_unsaved_file(), "No changed file is open"),
            "file.toggleWrap" | "file.toggleTree" | "file.refresh" => {
                let active = self.viewers.shown()
                    && match self.viewers.tabs.get(self.viewers.active) {
                        Some(View::File(_) | View::Changes) => true,
                        Some(View::Files) => command == "file.refresh",
                        _ => false,
                    };
                no(!active, "No file or changes view is open")
            }
            "file.copyContents" => {
                let active =
                    self.viewers.shown() && matches!(self.viewers.tabs.get(self.viewers.active), Some(View::File(_)));
                no(!active, "No file is open")
            }
            "file.togglePreview" | "file.toggleSplitPreview" => {
                let active = self.viewers.shown()
                    && matches!(
                        self.viewers.tabs.get(self.viewers.active),
                        Some(View::File(path)) if crate::viewers::is_markdown(path)
                            || (command == "file.togglePreview" && self.has_both_ways(path))
                    );
                no(!active, "No file with a preview is open")
            }
            "diff.toggleSplit" | "diff.toggleWhitespace" => {
                let active =
                    self.viewers.shown() && matches!(self.viewers.tabs.get(self.viewers.active), Some(View::Changes));
                no(!active, "Changes view is not open")
            }
            "diff.toggleFoldAll" => {
                let active = self.viewers.shown()
                    && matches!(self.viewers.tabs.get(self.viewers.active), Some(View::Changes | View::Files));
                no(!active, "No files or changes view is open")
            }
            "rightPanel.toggleMaximized" => views(),
            "rightPanel.close" => views().filter(|_| self.column().is_none() && self.open_float().is_none()),
            "layout.chatWider" | "layout.chatNarrower" => views().filter(|_| self.column().is_none()),
            "view.reopenClosed" => no(
                self.viewers.closed.is_empty()
                    && self.browser.closed.is_empty()
                    && self.closed_tabs.is_empty()
                    && !self.has_closed_windows,
                "Nothing was closed",
            ),
            "tab.duplicate" => no(self.stored.active.is_none(), "Home cannot be duplicated"),
            "terminal.toggle" | FOCUS_PAGE => None,
            _ if command.starts_with("thread.") => missing,
            _ if command.starts_with("preview.") && command != "preview.toggle" => page(),
            _ if command.starts_with("terminal.") || command.starts_with("layout.terminal") => terminal(),
            "project.next" | "project.previous" => no(self.stored.tabs.is_empty(), "Only Home is open"),
            "project.close" => no(self.stored.active.is_none(), "Home always stays open"),
            "project.new" => no(self.config.new_projects.is_empty(), "This server has no folder for new projects"),
            "update.open" => no(!self.update.is_able(), "Only in a released program"),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_is_there_once_with_a_name_and_a_group() {
        for (place, action) in ACTIONS.iter().enumerate() {
            assert!(ACTIONS[..place].iter().all(|it| it.id != action.id), "{} is there twice", action.id);
            assert!(!action.name.is_empty() && Part::ALL.contains(&action.part));
        }
        for part in Part::ALL {
            let mut names: Vec<_> = ACTIONS.iter().filter(|it| it.part == part).map(|it| it.name).collect();
            let count = names.len();
            names.sort_unstable();
            names.dedup();
            assert!(count > 0 && names.len() == count, "{}", part.name());
        }
    }

    #[test]
    fn every_tip_is_about_an_action_of_the_table() {
        for known in &slop_factory_server::tips::COMMANDS {
            assert!(known.id == "side-chat" || find(known.id).is_some(), "{}", known.id);
        }
    }
}
