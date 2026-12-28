//! What a finger on the picture means: a tap, a double tap or a slide.

use super::Screen;
use gpui_kit::*;
use std::time::{Duration, Instant};

/// How far a finger moves before it slides, in dp.
const SLOP: f32 = 12.;
/// The system has its own gestures so close to the edge of the screen, in dp.
const EDGE: f32 = 24.;
/// A second tap that begins this soon makes a double tap. Android has the same time.
const TWICE: Duration = Duration::from_millis(300);
/// After a double tap every tap jumps again for so long.
const AGAIN: Duration = Duration::from_millis(800);

/// A half of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Half {
    Left,
    Right,
}

impl Half {
    pub(super) fn of(at: Point<Pixels>, screen: &Screen) -> Self {
        if at.x < screen.size.width / 2. {
            Self::Left
        } else {
            Self::Right
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Motion {
    /// It can still be a tap.
    Rests,
    Slides,
    /// It moves sideways, or it came from an edge.
    Strays,
}

/// A finger that is down.
#[derive(Debug)]
pub(super) struct Finger {
    pub(super) start: Point<Pixels>,
    last: Point<Pixels>,
    motion: Motion,
    /// Whether the edges belong to the system.
    has_edges: bool,
}

impl Finger {
    pub(super) fn new(at: Point<Pixels>, has_edges: bool) -> Self {
        Self {
            start: at,
            last: at,
            motion: Motion::Rests,
            has_edges,
        }
    }

    /// How far up the finger has slid since the last time.
    pub(super) fn follow(&mut self, at: Point<Pixels>, screen: &Screen) -> Pixels {
        if self.motion == Motion::Rests {
            let way = at - self.start;
            let slop = screen.dp(SLOP);
            if way.x.abs().max(way.y.abs()) <= slop {
                return px(0.);
            }
            let edge = screen.dp(EDGE);
            let inside = Bounds::from_corners(
                point(edge, edge),
                point(screen.size.width - edge, screen.size.height - edge),
            );
            let is_slide = way.y.abs() > way.x.abs() && (!self.has_edges || inside.contains(&self.start));
            self.motion = if is_slide { Motion::Slides } else { Motion::Strays };
            // The first dp only say that it slides.
            self.last.y = self.start.y + if way.y > px(0.) { slop } else { -slop };
        }
        if self.motion == Motion::Strays {
            return px(0.);
        }
        let up = self.last.y - at.y;
        self.last = at;
        up
    }

    /// It does nothing more until it goes up.
    pub(super) fn stray(&mut self) {
        self.motion = Motion::Strays;
    }

    pub(super) fn is_tap(&self) -> bool {
        self.motion == Motion::Rests
    }

    pub(super) fn is_slide(&self) -> bool {
        self.motion == Motion::Slides
    }
}

/// Taps on the same half that jump.
#[derive(Clone, Copy, Debug)]
pub(super) struct Jump {
    pub(super) half: Half,
    pub(super) count: u32,
    at: Instant,
}

/// The taps on the picture. One that stays alone shows or hides the controls.
#[derive(Default)]
pub(super) struct Taps {
    last: Option<(Instant, Half)>,
    jump: Option<Jump>,
    /// Whether the finger that is down makes a double tap.
    is_second: bool,
}

impl Taps {
    pub(super) fn begin(&mut self, half: Half, now: Instant) {
        let is_soon = |(at, other): (Instant, Half)| other == half && now - at < TWICE;
        self.is_second = self.last.is_some_and(is_soon) || self.jump.is_some_and(|jump| is_soon((jump.at, jump.half)));
    }

    /// Whether this tap belongs to the one before, whatever is below the finger.
    pub(super) fn is_second(&self) -> bool {
        self.is_second
    }

    /// The finger was no tap on the picture.
    pub(super) fn cancel(&mut self) {
        self.is_second = false;
    }

    /// Whether this tap jumps.
    pub(super) fn end(&mut self, half: Half, now: Instant) -> bool {
        let old = self.jump(now).filter(|jump| jump.half == half);
        if !std::mem::take(&mut self.is_second) && old.is_none() {
            self.last = Some((now, half));
            return false;
        }
        self.last = None;
        self.jump = Some(Jump {
            half,
            count: old.map_or(0, |jump| jump.count) + 1,
            at: now,
        });
        true
    }

    /// Whether a tap has stayed alone. It says so once.
    pub(super) fn is_alone(&mut self, now: Instant) -> bool {
        let is_old = |(at, _): &mut (Instant, Half)| now - *at >= TWICE;
        !self.is_second && self.last.take_if(is_old).is_some()
    }

    /// The jumps that are still going on.
    pub(super) fn jump(&self, now: Instant) -> Option<Jump> {
        self.jump.filter(|jump| now - jump.at < AGAIN)
    }
}

#[cfg(test)]
mod tests {
    use super::{Finger, Half, Screen, Taps};
    use gpui_kit::{Edges, point, px, size};
    use std::time::{Duration, Instant};

    fn screen() -> Screen {
        Screen::new(size(px(360.), px(780.)), Edges::default(), px(16.))
    }

    fn finger(x: f32, y: f32) -> Finger {
        Finger::new(point(px(x), px(y)), true)
    }

    #[test]
    fn a_finger_that_trembles_is_a_tap() {
        let mut finger = finger(100., 400.);
        for (x, y) in [(103., 396.), (112., 412.), (88., 388.), (100., 400.)] {
            assert_eq!(finger.follow(point(px(x), px(y)), &screen()), px(0.));
        }
        assert!(finger.is_tap() && !finger.is_slide());
    }

    #[test]
    fn a_slide_counts_after_twelve_dp() {
        let mut finger = finger(100., 400.);
        assert_eq!(finger.follow(point(px(100.), px(385.)), &screen()), px(3.));
        assert_eq!(finger.follow(point(px(100.), px(375.)), &screen()), px(10.));
        // Later the finger can go sideways, and down again.
        assert_eq!(finger.follow(point(px(180.), px(380.)), &screen()), px(-5.));
        assert!(finger.is_slide() && !finger.is_tap());
        let mut down = self::finger(100., 400.);
        assert_eq!(down.follow(point(px(101.), px(420.)), &screen()), px(-8.));
    }

    #[test]
    fn a_finger_that_goes_sideways_changes_nothing() {
        let mut finger = finger(100., 400.);
        assert_eq!(finger.follow(point(px(120.), px(390.)), &screen()), px(0.));
        assert_eq!(finger.follow(point(px(120.), px(200.)), &screen()), px(0.));
        assert!(!finger.is_slide() && !finger.is_tap());
    }

    #[test]
    fn the_edges_belong_to_the_system() {
        for (x, y) in [(20., 400.), (340., 400.), (100., 10.), (100., 770.)] {
            let mut finger = finger(x, y);
            assert_eq!(finger.follow(point(px(x), px(y - 60.)), &screen()), px(0.), "{x} {y}");
            assert!(!finger.is_slide() && !finger.is_tap(), "{x} {y}");
        }
        for (x, y) in [(25., 400.), (335., 400.), (100., 25.), (100., 755.)] {
            let mut finger = finger(x, y);
            assert_eq!(finger.follow(point(px(x), px(y - 60.)), &screen()), px(48.), "{x} {y}");
        }
        // Nothing of the system is behind the head of a list.
        let mut finger = Finger::new(point(px(10.), px(400.)), false);
        assert_eq!(finger.follow(point(px(10.), px(460.)), &screen()), px(-48.));
    }

    #[test]
    fn a_finger_that_is_not_alone_changes_nothing() {
        for (x, y) in [(100., 400.), (100., 380.)] {
            // It can be in the middle of a slide.
            let mut finger = finger(100., 400.);
            finger.follow(point(px(x), px(y)), &screen());
            finger.stray();
            assert_eq!(finger.follow(point(px(100.), px(200.)), &screen()), px(0.));
            assert!(!finger.is_tap() && !finger.is_slide());
        }
    }

    #[test]
    fn distances_grow_with_the_scale() {
        let screen = Screen::new(size(px(720.), px(1560.)), Edges::default(), px(32.));
        let mut finger = finger(100., 800.);
        assert_eq!(finger.follow(point(px(100.), px(777.)), &screen), px(0.));
        assert_eq!(finger.follow(point(px(100.), px(770.)), &screen), px(6.));
    }

    fn at(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    /// Taps with the time when the finger goes down and up.
    fn tap(taps: &mut Taps, half: Half, start: Instant, [down, up]: [u64; 2]) -> bool {
        taps.begin(half, at(start, down));
        taps.end(half, at(start, up))
    }

    #[test]
    fn a_single_tap_waits_for_a_second_one() {
        let (mut taps, start) = (Taps::default(), Instant::now());
        assert!(!tap(&mut taps, Half::Left, start, [0, 60]));
        assert!(!taps.is_alone(at(start, 300)));
        assert!(taps.is_alone(at(start, 360)));
        assert!(!taps.is_alone(at(start, 400)), "a tap counts once");
    }

    #[test]
    fn more_taps_add_up() {
        let (mut taps, start) = (Taps::default(), Instant::now());
        assert!(!tap(&mut taps, Half::Right, start, [0, 60]));
        // The second finger is down for longer than the first tap waits.
        taps.begin(Half::Right, at(start, 340));
        assert!(!taps.is_alone(at(start, 500)));
        assert!(taps.end(Half::Right, at(start, 520)));
        assert!(tap(&mut taps, Half::Right, start, [900, 960]));
        assert!(tap(&mut taps, Half::Right, start, [1500, 1560]));
        assert_eq!(taps.jump(at(start, 1600)).map(|jump| jump.count), Some(3));
        assert!(!taps.is_alone(at(start, 2300)));
        // Then it starts again.
        assert!(taps.jump(at(start, 2400)).is_none());
        assert!(!tap(&mut taps, Half::Right, start, [2400, 2460]));
        assert!(tap(&mut taps, Half::Right, start, [2600, 2660]));
        assert_eq!(taps.jump(at(start, 2700)).map(|jump| jump.count), Some(1));
    }

    #[test]
    fn two_slow_taps_or_one_on_each_half_do_not_jump() {
        let (mut taps, start) = (Taps::default(), Instant::now());
        assert!(!tap(&mut taps, Half::Left, start, [0, 60]));
        assert!(!tap(&mut taps, Half::Left, start, [370, 420]));
        assert!(!tap(&mut taps, Half::Right, start, [500, 560]));
        assert!(taps.is_alone(at(start, 860)));
        // Not even while the other half jumps.
        assert!(tap(&mut taps, Half::Left, start, [370, 420]) || tap(&mut taps, Half::Left, start, [500, 520]));
        assert!(!tap(&mut taps, Half::Right, start, [600, 640]));
    }

    #[test]
    fn the_halves_meet_in_the_middle() {
        let half = |x: f32| Half::of(point(px(x), px(300.)), &screen());
        assert_eq!(
            [half(24.), half(179.), half(180.), half(350.)],
            [Half::Left, Half::Left, Half::Right, Half::Right]
        );
    }
}
