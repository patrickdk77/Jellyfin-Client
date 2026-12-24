use super::*;
use screensaver::Picture;
use std::{
    f32::consts::TAU,
    hash::{BuildHasher, BuildHasherDefault, DefaultHasher, RandomState},
};

const CODE: [&str; 10] = ["up", "up", "down", "down", "left", "right", "left", "right", "b", "a"];
const CODE_GAP: Duration = Duration::from_secs(2);
const HELD_GAP: Duration = Duration::from_secs(1);
/// Shares of the window width per second.
const SPEED: f32 = 0.12;
const EDGES: usize = 20;
const CORNER: f32 = 4.;
const COLORS: [u32; 6] = [0xff4b4b, 0xffb800, 0x5ce65c, 0x00d5ff, 0x7d7dff, 0xff5ce1];
const HUES: [f32; 5] = [0.52, 0.93, 0.76, 0.08, 0.6];
const COUNTDOWN: f32 = 5.;

/// The last keys and when they were typed.
#[derive(Default)]
pub(super) struct Code(Vec<(String, Instant)>);

impl Code {
    /// Whether this key completes the code.
    pub(super) fn typed(&mut self, key: &str, now: Instant) -> bool {
        if self.0.last().is_some_and(|(_, last)| now - *last > CODE_GAP) {
            self.0.clear();
        }
        if self.0.len() == CODE.len() {
            self.0.remove(0);
        }
        self.0.push((key.to_owned(), now));
        self.0.iter().map(|(key, _)| key).eq(CODE)
    }

    /// Whether the last key is still held down.
    pub(super) fn held(&mut self, key: &str, now: Instant) -> bool {
        let last = self.0.last_mut();
        let last = last.filter(|(last, at)| last == key && now - *at < HELD_GAP);
        last.map(|(_, at)| *at = now).is_some()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Egg {
    Poster,
    Jellyfish,
    Countdown,
}

impl Egg {
    pub(super) fn choose(last: Option<Self>, random: u64) -> Self {
        let mut eggs = vec![Self::Poster, Self::Jellyfish, Self::Countdown];
        eggs.retain(|egg| Some(*egg) != last);
        eggs[(random % eggs.len() as u64) as usize]
    }
}

pub(super) fn random() -> u64 {
    RandomState::new().hash_one(0)
}

/// A number from 0 to 1, always the same one for the same seed and place.
fn share(seed: u64, place: u64) -> f32 {
    let hash = BuildHasherDefault::<DefaultHasher>::default().hash_one((seed, place));
    (hash >> 40) as f32 / (1 << 24) as f32
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    /// The distance to the left and the top in shares of the free room. It turns around at every whole number.
    way: [f32; 2],
    edges: usize,
}

impl Place {
    /// Where it is some seconds later, and whether the last side it met was in a corner.
    fn after(self, time: f32, window: Size<f32>, side: Size<f32>) -> (Self, bool) {
        let room = [window.width - side.width, window.height - side.height].map(|room| room.max(1.));
        let far = time * SPEED * window.width;
        let way = [0, 1].map(|n| self.way[n] + far / room[n]);
        let edges = [0, 1].map(|n| (way[n].floor() - self.way[n].floor()) as usize);
        let top = way[1] - way[0].fract() * room[0] / room[1];
        let corner = edges[0] > 0 && (top - top.round()).abs() * room[1] <= CORNER;
        let place = Self {
            way: way.map(|way| way % 2.),
            edges: self.edges + edges[0] + edges[1],
        };
        (place, corner)
    }

    fn shares(self) -> [f32; 2] {
        self.way.map(|way| way.min(2. - way))
    }
}

/// A quarter of the height of the window, but never more than half of its width.
fn fit(picture: Size<f32>, window: Size<f32>) -> Size<f32> {
    let scale = (window.height / 4. / picture.height).min(window.width / 2. / picture.width);
    picture.map(|side| side * scale)
}

pub(super) struct Poster {
    pub(super) picture: Picture,
    start: Place,
    since: Instant,
}

impl Poster {
    pub(super) fn new(picture: Picture) -> Self {
        let seed = random();
        Self {
            picture,
            start: Place {
                way: [0, 1].map(|n| share(seed, n) * 2.),
                edges: 0,
            },
            since: Instant::now(),
        }
    }

    fn side(&self, window: Size<f32>) -> Size<f32> {
        fit(self.picture.image.size(0).map(|side| side.0.max(1) as f32), window)
    }

    fn place(&self, window: Size<f32>) -> (Place, bool) {
        let time = self.since.elapsed().as_secs_f32();
        self.start.after(time, window, self.side(window))
    }

    /// Whether it is time for the next one.
    pub(super) fn is_over(&self, window: &Window) -> bool {
        let (place, corner) = self.place(window.viewport_size().map(f32::from));
        corner || place.edges - self.start.edges >= EDGES
    }

    /// The same poster, going on from where another one is.
    pub(super) fn follow(self, last: &Self, window: &Window) -> Self {
        Self {
            start: last.place(window.viewport_size().map(f32::from)).0,
            since: Instant::now(),
            ..self
        }
    }

    pub(super) fn view(&self, window: &Window) -> Div {
        window.request_animation_frame();
        let room = window.viewport_size().map(f32::from);
        let side = self.side(room);
        let (place, _) = self.place(room);
        let [left, top] = place.shares();
        div().absolute().inset_0().bg(black()).child(
            div()
                .absolute()
                .left(px((room.width - side.width).max(0.) * left))
                .top(px((room.height - side.height).max(0.) * top))
                .w(px(side.width))
                .h(px(side.height))
                .border(px(side.height * 0.02))
                .border_color(rgb(COLORS[place.edges % COLORS.len()]))
                .child(img(self.picture.image.clone()).size_full().object_fit(ObjectFit::Cover)),
        )
    }
}

fn paint(path: PathBuilder, color: Background, window: &mut Window) {
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// Everything in shares of the window height, `x` in shares of the width.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Jellyfish {
    x: f32,
    /// The top of its bell.
    y: f32,
    size: f32,
    /// How far the bell is drawn together, from 0 to 1.
    pulse: f32,
    hue: f32,
    phase: f32,
}

/// The small ones, which are far away, come first.
fn jellyfish(seed: u64, time: f32) -> Vec<Jellyfish> {
    let count = 5 + seed % 4;
    let [left, start] = [0, 1].map(|place| share(seed, place));
    let fish = |n: u64| {
        let share = |place| share(seed, n * 2 + place);
        let size = 0.09 + 0.13 * (n as f32 + share(2)) / count as f32;
        let phase = share(3) * TAU;
        // Its tentacles have to be out of the picture before it starts again at the bottom.
        let way = 1.1 + 2.8 * size;
        let gone = (start + n as f32 * 0.57 + time * (0.02 + 0.15 * size) / way).fract();
        let beat = time * TAU / (2.6 + 8. * size) + phase;
        Jellyfish {
            x: 0.07 + 0.86 * (left + n as f32 * 0.755).fract() + 0.012 * (time * 0.35 + phase).sin(),
            y: 1.1 - gone * way - 0.05 * size * beat.cos(),
            size,
            pulse: 0.5 + 0.5 * beat.sin(),
            hue: HUES[((seed + n) % HUES.len() as u64) as usize],
            phase,
        }
    };
    (0..count).map(fish).collect()
}

impl Jellyfish {
    /// Its color with the opacity at the top and at the bottom.
    fn color(&self, light: f32, alpha: [f32; 2]) -> Background {
        let [top, bottom] = alpha.map(|alpha| hsla(self.hue, 0.8, light, alpha));
        linear_gradient(180., linear_color_stop(top, 0.), linear_color_stop(bottom, 1.))
    }

    fn paint(&self, time: f32, window: &mut Window) {
        let room = window.viewport_size();
        let unit = room.height * self.size;
        let (left, top) = (room.width * self.x, room.height * self.y);
        let at = |x: f32, y: f32| point(left + unit * x, top + unit * y);
        let (half, rim) = (0.5 - 0.1 * self.pulse, 0.56 + 0.1 * self.pulse);
        // Threads hang from the rim, the wide arms from the middle.
        for (threads, width, wide, length, color) in [
            (7, 0.014, 0.42, 1.9, self.color(0.8, [0.65, 0.])),
            (3, 0.06, 0.13, 1.25, self.color(0.85, [0.5, 0.])),
        ] {
            for n in 0..threads {
                let side = n as f32 / (threads - 1) as f32 * 2. - 1.;
                let length = length * (0.75 + 0.25 * (self.phase + n as f32 * 2.4).sin());
                let thread = |part: f32| {
                    let wave = (part * 5. - time * 1.7 + self.phase + n as f32 * 0.8).sin();
                    let x = side * (half / 0.5) * wide * (1. - 0.25 * part) + wave * 0.11 * part;
                    at(x, rim + length * part)
                };
                let mut path = PathBuilder::stroke(unit * width);
                path.move_to(thread(0.));
                for step in 0..8 {
                    path.curve_to(thread((step + 1) as f32 / 8.), thread((step as f32 + 0.5) / 8.));
                }
                paint(path, color, window);
            }
        }

        let glow = Bounds::from_corners(at(-half, 0.), at(half, rim));
        let shadow = BoxShadow::new(px(0.), px(0.), hsla(self.hue, 0.8, 0.6, 0.35)).blur_radius(unit * 0.22);
        window.paint_drop_shadows(glow, Corners::all(unit * 0.3), &[shadow]);
        for (scale, light, alpha) in [(1., 0.72, [0.85, 0.35]), (0.6, 0.9, [0.1, 0.6])] {
            let bell = |x: f32, y: f32| at(x * half * scale, rim * (1. - scale) * 0.7 + y * rim * scale);
            let mut path = PathBuilder::fill();
            path.move_to(bell(-1., 1.));
            path.cubic_bezier_to(bell(0., 0.), bell(-1.08, 0.35), bell(-0.62, 0.));
            path.cubic_bezier_to(bell(1., 1.), bell(0.62, 0.), bell(1.08, 0.35));
            for n in 0..5 {
                let end = 1. - 0.4 * (n + 1) as f32;
                path.curve_to(bell(end, 1.), bell(end + 0.2, 1.18));
            }
            path.close();
            paint(path, self.color(light, alpha), window);
        }
    }
}

/// One picture of the old film. It has 12 of them in a second.
#[derive(Debug, PartialEq)]
struct Frame {
    number: u32,
    /// The part of the turn that the hand has made.
    hand: f32,
    dark: f32,
    /// Place and strength of the scratches.
    scratches: Vec<[f32; 2]>,
}

fn frame(seed: u64, time: f32) -> Frame {
    let time = time.clamp(0., COUNTDOWN - 0.001);
    let picture = (time * 12.) as u64 * 16;
    let count = (share(seed, picture) * 5.) as u64;
    Frame {
        number: (COUNTDOWN - time).ceil() as u32,
        hand: time.fract(),
        dark: 0.07 * share(seed, picture + 1),
        scratches: (1..=count)
            .map(|n| [n * 2, n * 2 + 1].map(|place| share(seed, picture + place)))
            .collect(),
    }
}

/// An easter egg that needs nothing from the server.
pub(super) struct Drawing {
    egg: Egg,
    seed: u64,
    since: Instant,
}

impl Drawing {
    pub(super) fn new(egg: Egg) -> Self {
        Self {
            egg,
            seed: random(),
            since: Instant::now(),
        }
    }

    /// It covers the app at once, and does not fade in.
    pub(super) fn is_cut(&self) -> bool {
        self.egg == Egg::Countdown
    }

    pub(super) fn is_over(&self) -> bool {
        self.egg == Egg::Countdown && self.since.elapsed().as_secs_f32() >= COUNTDOWN
    }

    pub(super) fn view(&self, window: &Window) -> Div {
        window.request_animation_frame();
        let time = self.since.elapsed().as_secs_f32();
        let view = div().absolute().inset_0().overflow_hidden();
        if self.egg == Egg::Countdown {
            return countdown(view, &frame(self.seed, time), window);
        }
        let fish = jellyfish(self.seed, time);
        let draw =
            move |_, _: (), window: &mut Window, _: &mut App| fish.iter().for_each(|fish| fish.paint(time, window));
        view.bg(linear_gradient(
            180.,
            linear_color_stop(rgb(0x0b3f6b), 0.),
            linear_color_stop(rgb(0x020817), 1.),
        ))
        .child(canvas(|_, _, _| (), draw).absolute().inset_0())
    }
}

fn countdown(view: Div, frame: &Frame, window: &Window) -> Div {
    let Size { width, height } = window.viewport_size();
    let ink = rgb(0x1d1c1a);
    let line = height * 0.004;
    let bar = |left: Pixels, top: Pixels, width: Pixels, height: Pixels| {
        div().absolute().left(left).top(top).w(width).h(height)
    };
    let circle = |share: f32| {
        let side = height * share;
        bar((width - side) / 2., (height - side) / 2., side, side)
            .rounded_full()
            .border(line * 1.5)
            .border_color(ink)
    };
    let hand = frame.hand;
    let draw = move |_, _: (), window: &mut Window, _: &mut App| {
        let middle = point(width / 2., height / 2.);
        let far = width + height;
        let end = middle + point(far * (hand * TAU).sin(), far * -(hand * TAU).cos());
        let mut swept = PathBuilder::fill();
        swept.move_to(middle);
        swept.line_to(middle - point(px(0.), far));
        swept.arc_to(point(far, far), px(0.), hand > 0.5, true, end);
        swept.close();
        let mut line = PathBuilder::stroke(height * 0.007);
        line.move_to(middle);
        line.line_to(end);
        paint(swept, rgba(0x1d1c1a50).into(), window);
        paint(line, ink.into(), window);
    };
    let scratches = frame.scratches.iter().map(|[left, strength]| {
        bar(width * *left, px(0.), line * (0.2 + 0.4 * strength), height).bg(white().opacity(0.25 + 0.4 * strength))
    });
    view.bg(rgb(0xa9a69e))
        .child(canvas(|_, _, _| (), draw).absolute().inset_0())
        .child(bar((width - line) / 2., px(0.), line, height).bg(ink))
        .child(bar(px(0.), (height - line) / 2., width, line).bg(ink))
        .children([0.86, 0.74].map(circle))
        .child(
            bar(px(0.), px(0.), width, height)
                .flex()
                .items_center()
                .justify_center()
                .text_size(height * 0.6)
                .line_height(relative(1.))
                .font_weight(FontWeight::BOLD)
                .text_color(ink)
                .child(frame.number.to_string()),
        )
        .children(scratches)
        .child(bar(px(0.), px(0.), width, height).bg(black().opacity(frame.dark)))
}

#[cfg(test)]
mod tests {
    use super::{
        CODE, COUNTDOWN, Code, Duration, EDGES, Egg, Instant, Place, SPEED, fit, frame, jellyfish, share, size,
    };

    #[test]
    fn only_the_whole_code_counts() {
        let start = Instant::now();
        let count = |keys: &str, ms| {
            let mut code = Code::default();
            let keys = keys.split(' ').enumerate();
            keys.filter(|(n, key)| code.typed(key, start + Duration::from_millis(*n as u64 * ms)))
                .count()
        };
        let code = CODE.join(" ");
        assert_eq!(count(&code, 100), 1);
        assert_eq!(count(&code, 2000), 1);
        assert_eq!(count(&code, 2001), 0);
        assert_eq!(count(&code[..code.len() - 2], 100), 0);
        assert_eq!(count(&code.replace("right b", "right x b"), 100), 0);
        assert_eq!(count(&format!("up up down x {code}"), 100), 1);
        assert_eq!(count(&format!("up up up {code}"), 100), 1);
        assert_eq!(count(&format!("up up down down left {code}"), 100), 1);
        assert_eq!(count(&format!("{code} {code}"), 100), 2);
    }

    #[test]
    fn the_last_key_may_be_held() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut code = Code::default();
        assert!(!code.held("a", at(0)));
        code.typed("a", at(0));
        assert!(!code.held("b", at(600)));
        assert!(code.held("a", at(600)) && code.held("a", at(1500)));
        assert!(!code.held("a", at(2500)));
    }

    #[test]
    fn each_time_another_one_comes() {
        let eggs = [Egg::Poster, Egg::Jellyfish, Egg::Countdown];
        for last in eggs {
            let next: Vec<_> = (0..4).map(|random| Egg::choose(Some(last), random)).collect();
            assert!(!next.contains(&last) && next[0] != next[1] && next[..2] == next[2..]);
        }
        assert_eq!([0, 1, 2].map(|random| Egg::choose(None, random)), eggs);
    }

    #[test]
    fn the_poster_turns_at_the_sides_and_takes_the_next_color_there() {
        let (window, side) = (size(1920., 1080.), size(180., 270.));
        let room = [window.width - side.width, window.height - side.height];
        for (seed, rate) in [(1, 60.), (2, 60.), (3, 144.)] {
            let start = Place {
                way: [0, 1].map(|n| share(seed, n) * 2.),
                edges: 0,
            };
            let at = |n: usize| start.after(n as f32 / rate, window, side).0;
            let step = SPEED * window.width / rate;
            let mut turns = [0; 2];
            let mut last = at(0);
            for n in 1..(60. * rate) as usize {
                let next = at(n);
                let [b, c] = [last, next].map(Place::shares);
                let mut met = 0;
                for axis in 0..2 {
                    assert!((0. ..=1.).contains(&c[axis]));
                    let [b, c] = [b, c].map(|share| share[axis] * room[axis]);
                    let turned = next.way[axis].floor() != last.way[axis].floor();
                    if turned {
                        assert!([b, c].iter().all(|side| side.min(room[axis] - side) <= step), "{b} {c}");
                    } else {
                        assert!(((c - b).abs() - step).abs() < 0.05, "{b} {c}");
                        assert_eq!(c > b, next.way[axis] < 1.);
                    }
                    turns[axis] += usize::from(turned);
                    met += usize::from(turned);
                }
                assert_eq!(next.edges - last.edges, met);
                last = next;
            }
            assert!(
                turns[0] >= 7 && turns[1] >= 16 && turns[0] + turns[1] > EDGES,
                "{turns:?}"
            );
        }
    }

    #[test]
    fn the_next_poster_goes_on_from_the_same_place() {
        let (window, side) = (size(1280., 720.), size(120., 180.));
        let start = Place {
            way: [0.3, 1.6],
            edges: 4,
        };
        for time in [3., 9., 20.] {
            let (half, whole) = (
                start.after(time, window, side).0,
                start.after(time * 2., window, side).0,
            );
            let twice = half.after(time, window, side).0;
            assert_eq!(twice.edges, whole.edges);
            assert!([0, 1].iter().all(|n| (twice.way[*n] - whole.way[*n]).abs() < 0.001));
        }
        let picture = size(200., 300.);
        assert_eq!(fit(picture, size(1920., 1080.)), size(180., 270.));
        for (window, side) in [
            (size(300., 3600.), size(150., 225.)),
            (size(300., 300.), size(50., 75.)),
            (size(4000., 240.), size(40., 60.)),
        ] {
            assert_eq!(fit(picture, window), side);
            let place = start.after(12., window, side).0;
            assert!(place.shares().iter().all(|share| (0. ..=1.).contains(share)));
        }
    }

    #[test]
    fn a_corner_is_met_within_four_pixels() {
        let (window, side) = (size(1200., 1200.), size(200., 200.));
        let corner = |x: f32, y: f32, time| {
            let start = Place {
                way: [x / 1000., y / 1000.],
                edges: 0,
            };
            start.after(time, window, side).1
        };
        // The speed is 144 pixels per second.
        for (y, met) in [(856., true), (853., true), (859., true), (851., false), (861., false)] {
            assert_eq!(corner(856., y, 1.1), met, "{y}");
            assert!(!corner(856., y, 0.9));
        }
        assert!(corner(856., 856., 7.) && !corner(856., 853., 0.5));
        // From the right side back to the left one, with the other corner.
        assert!(corner(1856., 856., 1.1) && !corner(856., 356., 1.1));
        assert!(!corner(0., 0., 0.5));
    }

    #[test]
    fn jellyfish_drift_up_and_come_back_from_below() {
        let mut counts = [0; 9];
        for seed in 0..40 {
            let fish = jellyfish(seed, 0.);
            counts[fish.len()] += 1;
            assert_eq!(fish, jellyfish(seed, 0.));
            assert!(fish.windows(2).all(|pair| pair[0].size < pair[1].size));
            let mut last = fish;
            for n in 1..1200 {
                let next = jellyfish(seed, n as f32 / 10.);
                for (a, b) in last.iter().zip(&next) {
                    assert!((0.0..1.0).contains(&b.x) && (0.0..=1.0).contains(&b.pulse) && (b.x - a.x).abs() < 0.001);
                    if a.y - b.y < -0.5 {
                        // From above the window, with all of its tentacles, to below it.
                        assert!(a.y + 2.6 * a.size < 0. && b.y > 1., "{a:?} {b:?}");
                    } else {
                        assert!((0.0..0.015).contains(&(a.y - b.y)), "{a:?} {b:?}");
                    }
                }
                last = next;
            }
        }
        assert!(counts[..5].iter().all(|count| *count == 0) && counts[5..].iter().all(|count| *count > 0));
    }

    #[test]
    fn the_countdown_takes_a_second_for_each_number() {
        for (time, number, hand) in [
            (0., 5, 0.),
            (0.5, 5, 0.5),
            (0.99, 5, 0.99),
            (1.25, 4, 0.25),
            (2.75, 3, 0.75),
            (3.1, 2, 0.1),
            (4.5, 1, 0.5),
            (COUNTDOWN + 1., 1, 0.999),
        ] {
            let frame = frame(7, time);
            assert_eq!(frame.number, number, "{time}");
            assert!((frame.hand - hand).abs() < 0.001, "{time}");
        }
        let frames: Vec<_> = (0..60).map(|n| frame(7, (n as f32 + 0.5) / 12.)).collect();
        assert_eq!(frames[30], frame(7, 30.5 / 12.));
        assert!(
            frames
                .iter()
                .all(|frame| frame.dark <= 0.07 && frame.scratches.len() < 5)
        );
        assert!(frames.windows(2).all(|pair| pair[0].dark != pair[1].dark));
        assert!(frames.iter().any(|frame| frame.scratches.is_empty()));
        assert!(frames.iter().any(|frame| frame.scratches.len() > 2));
    }
}
