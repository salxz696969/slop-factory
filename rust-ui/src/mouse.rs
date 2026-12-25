//! The mouse for programs in a terminal that ask for it, such as an editor. With Shift held it selects
//! text instead, as in other terminals.

use eframe::egui::{Event, Modifiers, PointerButton, Pos2, Rect, Response, Ui};
use vt100::{MouseProtocolEncoding as Encoding, MouseProtocolMode as Mode, Screen};

/// The button that is held, and the cell the program heard of last.
#[derive(Default)]
pub struct Mouse {
    held: Option<u8>,
    last: Option<(u16, u16)>,
}

#[derive(Clone, Copy, PartialEq)]
enum What {
    Down,
    Up,
    Move,
}

const MOVED: u8 = 32;
const WHEEL: u8 = 64;

fn held_keys(modifiers: Modifiers) -> u8 {
    4 * u8::from(modifiers.shift) + 8 * u8::from(modifiers.alt) + 16 * u8::from(modifiers.ctrl)
}

/// What xterm sends for this. Cells are counted from 0 here, and from 1 there.
fn report(code: u8, what: What, (column, row): (u16, u16), encoding: Encoding) -> String {
    let (column, row) = (column + 1, row + 1);
    let code = if what == What::Move { code + MOVED } else { code };
    if encoding == Encoding::Sgr {
        let end = if what == What::Up { 'm' } else { 'M' };
        return format!("\x1b[<{code};{column};{row}{end}");
    }
    // The old forms do not say which button was let go.
    let code = if what == What::Up { code & !3 | 3 } else { code };
    // Without UTF-8 each number is one byte, and the server takes only text, so cells far out are left out.
    let most = if encoding == Encoding::Utf8 { 2015 } else { 95 };
    if column > most || row > most {
        return String::new();
    }
    let letter = |number: u16| char::from_u32(u32::from(number) + 32).unwrap_or(' ');
    format!("\x1b[M{}{}{}", letter(u16::from(code)), letter(column), letter(row))
}

pub fn wants(screen: &Screen, modifiers: Modifiers) -> bool {
    screen.mouse_protocol_mode() != Mode::None && !modifiers.shift
}

/// The wheel, turned by so many lines.
pub fn wheel(screen: &Screen, up: bool, lines: usize, cell: (u16, u16), modifiers: Modifiers) -> String {
    let code = WHEEL + u8::from(!up) + held_keys(modifiers);
    report(code, What::Down, cell, screen.mouse_protocol_encoding()).repeat(lines.min(10))
}

impl Mouse {
    /// What the program must hear about the buttons and moves since the last picture.
    pub fn follow(
        &mut self,
        ui: &Ui,
        response: &Response,
        area: Rect,
        screen: &Screen,
        cell_at: impl Fn(Pos2) -> (u16, u16),
    ) -> String {
        let (mode, encoding) = (screen.mouse_protocol_mode(), screen.mouse_protocol_encoding());
        let mut out = String::new();
        let events: Vec<Event> = ui.input(|input| input.events.clone());
        for event in events {
            match event {
                Event::PointerButton { pos, button, pressed, modifiers } => {
                    let code = match button {
                        PointerButton::Primary => 0,
                        PointerButton::Middle => 1,
                        PointerButton::Secondary => 2,
                        _ => continue,
                    };
                    let here = response.contains_pointer() && area.contains(pos);
                    if pressed && here {
                        self.held = Some(code);
                        out += &report(code + held_keys(modifiers), What::Down, cell_at(pos), encoding);
                    } else if !pressed && self.held.take_if(|held| *held == code).is_some() && mode != Mode::Press {
                        out += &report(code + held_keys(modifiers), What::Up, cell_at(pos), encoding);
                    }
                    self.last = Some(cell_at(pos));
                }
                Event::PointerMoved(pos) => {
                    let tells = match self.held {
                        Some(_) => matches!(mode, Mode::ButtonMotion | Mode::AnyMotion),
                        None => mode == Mode::AnyMotion && response.contains_pointer() && area.contains(pos),
                    };
                    let cell = cell_at(pos);
                    if tells && self.last != Some(cell) {
                        self.last = Some(cell);
                        let keys = held_keys(ui.input(|input| input.modifiers));
                        out += &report(self.held.unwrap_or(3) + keys, What::Move, cell, encoding);
                    }
                }
                _ => {}
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_are_those_of_xterm() {
        assert_eq!(report(0, What::Down, (0, 0), Encoding::Sgr), "\x1b[<0;1;1M");
        assert_eq!(report(2, What::Up, (9, 4), Encoding::Sgr), "\x1b[<2;10;5m");
        assert_eq!(report(0, What::Move, (9, 4), Encoding::Sgr), "\x1b[<32;10;5M");
        assert_eq!(report(0, What::Down, (0, 0), Encoding::Default), "\x1b[M !!");
        assert_eq!(report(1, What::Up, (0, 0), Encoding::Default), "\x1b[M#!!");
        assert_eq!(report(0, What::Down, (200, 0), Encoding::Default), "");
    }

    #[test]
    fn only_a_program_that_asked_gets_the_mouse() {
        let mut parser = vt100::Parser::new(24.try_into().unwrap(), 80.try_into().unwrap(), 0);
        assert!(!wants(parser.screen(), Modifiers::NONE));
        parser.process(b"\x1b[?1002h\x1b[?1006h");
        assert!(wants(parser.screen(), Modifiers::NONE));
        assert!(!wants(parser.screen(), Modifiers::SHIFT));
        assert_eq!(wheel(parser.screen(), true, 2, (0, 0), Modifiers::NONE), "\x1b[<64;1;1M\x1b[<64;1;1M");
    }
}
