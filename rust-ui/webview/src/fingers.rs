//! What two fingers on the touchpad mean, by the same rules as in Chrome (`direct_manipulation_event_handler_win.cc`).

/// What two fingers did on the touchpad since the last question.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fingers {
    /// How far they moved what is below them, right and down, in pixels of the screen.
    pub moved: [i32; 2],
    /// How many times as far apart they are.
    pub grown: f32,
    /// How far they went apart when Windows tells it as a wheel, in notches.
    pub turned: f32,
    /// They are there, or what they moved still glides. Ask again for the next picture.
    pub busy: bool,
}

impl Default for Fingers {
    fn default() -> Self {
        Fingers { moved: [0, 0], grown: 1.0, turned: 0.0, busy: false }
    }
}

#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Phase {
    #[default]
    Rests,
    Moves,
    /// The fingers left, and Windows lets it run out.
    Glides,
}

/// Turns the place and size of the imagined page, which Windows moves, into steps.
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug)]
pub(crate) struct Track {
    at: [i32; 2],
    scale: f32,
    /// While fingers go apart Windows also reports a move, which nobody made.
    pinches: bool,
    phase: Phase,
    /// The fingers are on the touchpad.
    pub touched: bool,
    news: Fingers,
}

#[cfg(any(windows, test))]
impl Default for Track {
    fn default() -> Self {
        let (phase, news) = (Phase::Rests, Fingers::default());
        Track { at: [0, 0], scale: 1.0, pinches: false, phase, touched: false, news }
    }
}

#[cfg(any(windows, test))]
impl Track {
    pub fn page_moved(&mut self, scale: f32, at: [f32; 2]) {
        if scale <= 0.0 {
            return;
        }
        // Whole pixels, or letters and boxes would tremble against each other.
        let at = at.map(|part| part as i32);
        self.pinches |= (scale - 1.0).abs() > 0.00001;
        if self.pinches {
            self.news.grown *= scale / self.scale;
        } else {
            self.news.moved[0] += at[0] - self.at[0];
            self.news.moved[1] += at[1] - self.at[1];
        }
        (self.at, self.scale) = (at, scale);
    }

    /// Says whether the imagined page has to go back to its place, because all is over.
    pub fn now(&mut self, phase: Phase) -> bool {
        let before = std::mem::replace(&mut self.phase, phase);
        if before == Phase::Glides && phase == Phase::Moves {
            self.pinches = false;
        }
        if phase != Phase::Rests {
            return false;
        }
        let away = self.scale != 1.0 || self.at != [0, 0];
        (self.at, self.scale, self.pinches) = ([0, 0], 1.0, false);
        away
    }

    pub fn is_busy(&self) -> bool {
        self.touched || self.phase != Phase::Rests
    }

    pub fn take(&mut self) -> Fingers {
        let busy = self.is_busy();
        Fingers { busy, ..std::mem::take(&mut self.news) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_follows_the_fingers_and_glides_on() {
        let mut track = Track { touched: true, ..Track::default() };
        track.now(Phase::Moves);
        track.page_moved(1.0, [0.0, -3.6]);
        track.page_moved(1.0, [0.4, -10.2]);
        assert_eq!(track.take(), Fingers { moved: [0, -10], busy: true, ..Fingers::default() });
        track.touched = false;
        assert!(!track.now(Phase::Glides));
        track.page_moved(1.0, [0.4, -25.9]);
        assert_eq!(track.take(), Fingers { moved: [0, -15], busy: true, ..Fingers::default() });
        // At the end the page goes back without moving anything.
        assert!(track.now(Phase::Rests));
        track.page_moved(1.0, [0.0, 0.0]);
        assert!(!track.now(Phase::Rests));
        assert_eq!(track.take(), Fingers::default());
    }

    #[test]
    fn fingers_that_go_apart_move_nothing() {
        let mut track = Track::default();
        track.now(Phase::Moves);
        track.page_moved(1.0, [0.0, 2.0]);
        track.page_moved(1.25, [-40.0, -30.0]);
        track.page_moved(1.5, [-80.0, -60.0]);
        track.page_moved(0.0, [0.0, 0.0]);
        let Fingers { moved, grown, .. } = track.take();
        assert!(moved == [0, 2] && (grown - 1.5).abs() < 0.0001);
        assert!(track.now(Phase::Rests));
        track.now(Phase::Moves);
        track.page_moved(1.0, [0.0, 5.0]);
        assert_eq!(track.take().moved, [0, 5]);
    }
}
