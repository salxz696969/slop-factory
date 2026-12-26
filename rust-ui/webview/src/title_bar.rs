//! The bar at the top of a window, which the app draws itself: where it can be dragged, and its three buttons. Windows asks
//! what is under the mouse at any time, also between two pictures, so the app says it with each one.

use crate::wire::{Area, Window};
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Minimize,
    /// Makes the window as large as the screen, or as it was before.
    Maximize,
    Close,
}

/// In pixels, as the last picture shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TitleBar {
    pub area: Area,
    /// Parts of it that belong to the app, such as tabs and menus. The rest moves the window.
    pub taken: Vec<Area>,
    pub buttons: Vec<(Button, Area)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Button(Button),
    /// Moves the window, and a double click makes it large.
    Drag,
    App,
}

/// The mouse at the buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mouse {
    pub over: Option<Button>,
    pub down: Option<Button>,
}

#[derive(Default)]
struct Known {
    bar: TitleBar,
    mouse: Mouse,
    /// The least width and height of the content, in pixels.
    smallest: (i32, i32),
}

thread_local! {
    static BARS: RefCell<HashMap<isize, Known>> = RefCell::default();
}

fn has(area: &Area, x: i32, y: i32) -> bool {
    (area.x..area.right()).contains(&x) && (area.y..area.bottom()).contains(&y)
}

/// From now on the app draws the bar of this window.
pub fn begin_title_bar(window: Window) {
    BARS.with_borrow_mut(|bars| {
        bars.entry(window.0).or_default();
    });
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn forget(window: Window) {
    BARS.with_borrow_mut(|bars| bars.remove(&window.0));
}

/// What the mouse does at the buttons, or nothing when Windows draws the bar of this window.
pub fn title_bar(window: Window) -> Option<Mouse> {
    BARS.with_borrow(|bars| bars.get(&window.0).map(|known| known.mouse))
}

pub fn set_title_bar(window: Window, bar: TitleBar) {
    BARS.with_borrow_mut(|bars| {
        if let Some(known) = bars.get_mut(&window.0) {
            known.bar = bar;
        }
    });
}

/// How small the content may get. The window library adds a caption to what it is told, and makes the window larger with it.
pub fn set_smallest(window: Window, width: i32, height: i32) {
    BARS.with_borrow_mut(|bars| {
        if let Some(known) = bars.get_mut(&window.0) {
            known.smallest = (width, height);
        }
    });
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn smallest(window: Window) -> Option<(i32, i32)> {
    let smallest = BARS.with_borrow(|bars| bars.get(&window.0).map(|known| known.smallest));
    smallest.filter(|smallest| *smallest != (0, 0))
}

/// What is at this place of the window.
pub fn spot(window: Window, x: i32, y: i32) -> Spot {
    BARS.with_borrow(|bars| {
        let Some(Known { bar, .. }) = bars.get(&window.0) else { return Spot::App };
        if let Some((button, _)) = bar.buttons.iter().find(|(_, area)| has(area, x, y)) {
            return Spot::Button(*button);
        }
        let free = has(&bar.area, x, y) && !bar.taken.iter().any(|area| has(area, x, y));
        if free { Spot::Drag } else { Spot::App }
    })
}

/// Gives whether the buttons look different now.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn mouse(window: Window, change: impl FnOnce(&mut Mouse)) -> bool {
    BARS.with_borrow_mut(|bars| {
        let Some(Known { mouse, .. }) = bars.get_mut(&window.0) else { return false };
        let before = *mouse;
        change(mouse);
        // A button that was left while it was held is let go.
        mouse.down.take_if(|down| mouse.over != Some(*down));
        *mouse != before
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Window = Window(7);

    fn area(x: i32, width: i32) -> Area {
        Area { x, y: 0, width, height: 46 }
    }

    #[test]
    fn the_bar_moves_the_window_where_nothing_else_is() {
        assert_eq!((title_bar(WINDOW), spot(WINDOW, 5, 5)), (None, Spot::App));
        begin_title_bar(WINDOW);
        let buttons =
            vec![(Button::Minimize, area(862, 46)), (Button::Maximize, area(908, 46)), (Button::Close, area(954, 46))];
        // A menu lies over the bar and a button, and the button is still there.
        set_title_bar(WINDOW, TitleBar { area: area(0, 1000), taken: vec![area(40, 200), area(800, 80)], buttons });
        let spots = [10, 40, 239, 240, 830, 870, 908, 999].map(|x| spot(WINDOW, x, 0));
        let button = Spot::Button;
        let wanted = [
            Spot::Drag,
            Spot::App,
            Spot::App,
            Spot::Drag,
            Spot::App,
            button(Button::Minimize),
            button(Button::Maximize),
            button(Button::Close),
        ];
        assert_eq!(spots, wanted);
        assert_eq!((spot(WINDOW, 999, 45), spot(WINDOW, 999, 46)), (button(Button::Close), Spot::App));
        forget(WINDOW);
        assert_eq!(spot(WINDOW, 999, 0), Spot::App);
    }

    #[test]
    fn a_button_that_is_left_is_let_go() {
        begin_title_bar(WINDOW);
        let close = Some(Button::Close);
        assert!(mouse(WINDOW, |mouse| mouse.over = close));
        assert!(!mouse(WINDOW, |mouse| mouse.over = close));
        assert!(mouse(WINDOW, |mouse| mouse.down = close));
        assert_eq!(title_bar(WINDOW), Some(Mouse { over: close, down: close }));
        assert!(mouse(WINDOW, |mouse| mouse.over = None));
        mouse(WINDOW, |mouse| mouse.over = close);
        assert_eq!(title_bar(WINDOW), Some(Mouse { over: close, down: None }));
        forget(WINDOW);
    }
}
