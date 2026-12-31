//! The guide of Live TV: the channels at the left side, the time at the top, and a box for every program.
//!
//! The selection is a channel and a time. The program that has this time is the selected one, so an answer of the
//! server that comes late can not move the selection. Without a kind of programs the channels come in parts like the
//! titles of a library, and their programs in parts of `PART` for the ones that are on the screen. With a kind the
//! page has all its channels and programs of a day, see `browse::Page::load`.
use super::{
    card::{Cards, Row, Seat, Shape, length, text_line},
    home::{Fact, Space, Words, plot},
    library::{CHIP, Chip, OPEN_TAB, RING, TAB},
    *,
};
use jfc_core::api::Result;
use jiff::{Timestamp, tz::TimeZone};
use std::rc::Rc;

/// The height of a row and of its boxes.
const STEP: f32 = 96.;
const BOX: f32 = 84.;
/// Where the boxes start, how wide a minute is, and the space after a box.
const TIME: f32 = 470.;
const MINUTE: f32 = 9.;
const SPACE: f32 = 8.;
/// The space at the left and right side of a name, and the one in a small box.
const PAD: f32 = 24.;
const SMALL_PAD: f32 = 10.;
/// The picture of the selected program.
const PICTURE: f32 = 480.;
const PICTURE_TOP: f32 = 120.;

const HALF_HOUR: i64 = 1800;
const HOUR: i64 = 3600;
/// The programs of a channel come in parts of this length, which start at the same times for all of them.
const PART: i64 = 6 * HOUR;
/// How far a step goes where no program is.
const EMPTY: i64 = 2 * HOUR;
/// The last time that can be selected. The server has no more than 14 days.
const LAST: i64 = 15 * browse::GUIDE_DAY;
/// The guide on the server can change, so a part is asked for again after this time.
const OLD: Duration = Duration::from_secs(3600);
/// From an answer with an error to the next try.
const AGAIN: Duration = Duration::from_secs(10);

const GRID: &str = "guideTab tvguide > programContainer > guideVerticalScroller programGrid";
const CHANNEL: &str =
    "tvguide > guideVerticalScroller > channelsContainer > <button guide-channelHeaderCell clearButton itemAction";
const PROGRAM: [&str; 2] = [
    "tvguide > guideVerticalScroller > programGrid guideScroller > channelPrograms > <button programCell itemAction",
    "tvguide > guideVerticalScroller > programGrid guideScroller > channelPrograms > <button programCell itemAction > guideProgramName",
];
const RUNNING: [&str; 2] = [
    "tvguide > guideVerticalScroller > programGrid guideScroller > channelPrograms > <button programCell programCell-active itemAction",
    "tvguide > guideVerticalScroller > programGrid guideScroller > channelPrograms > <button programCell programCell-active itemAction > guideProgramName",
];

fn floor(time: i64) -> i64 {
    time.div_euclid(HALF_HOUR) * HALF_HOUR
}

fn seconds(date: &Option<String>) -> Option<i64> {
    Some(date.as_ref()?.parse::<Timestamp>().ok()?.as_second())
}

/// A program as the guide needs it. The rest of the answer of the server would fill the memory.
#[derive(Clone)]
pub(crate) struct Show {
    pub(crate) item: Item,
    name: SharedString,
    episode: String,
    pub(crate) start: i64,
    pub(crate) end: i64,
    /// What the server records it with, or empty.
    pub(crate) timer: String,
    pub(super) is_recording: bool,
    pub(super) is_series: bool,
    /// The server records the series, but it can leave out this one.
    pub(super) is_planned: bool,
}

impl Show {
    pub(crate) fn new(mut item: Item) -> Option<Self> {
        let (start, end) = (seconds(&item.start_date)?, seconds(&item.end_date)?);
        let raw = std::mem::take(&mut item.raw);
        (start < end).then(|| Self {
            start,
            end,
            timer: raw["TimerId"].as_str().unwrap_or_default().to_owned(),
            is_recording: raw["Status"] == "InProgress",
            is_series: raw["IsSeries"] == true,
            is_planned: raw["SeriesTimerId"].as_str().is_some_and(|id| !id.is_empty()),
            name: item.name.clone().into(),
            episode: raw["EpisodeTitle"].as_str().unwrap_or_default().to_owned(),
            item,
        })
    }
}

/// A program at its place in the row of a channel. It ends where the next one starts, also if the guide says otherwise.
#[derive(Clone)]
struct Entry {
    start: i64,
    end: i64,
    show: Arc<Show>,
}

/// A box in a row: a program, or a time without one. `is_known` is false while the server has not sent the part.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cell {
    start: i64,
    end: i64,
    program: Option<usize>,
    is_known: bool,
}

impl Cell {
    fn has(&self, time: i64) -> bool {
        (self.start..self.end).contains(&time)
    }
}

/// A box in a row as a phone draws it.
pub(crate) struct Slot {
    pub(crate) start: i64,
    pub(crate) end: i64,
    pub(crate) show: Option<Arc<Show>>,
    /// False while the server has not sent the programs of this time.
    pub(crate) is_known: bool,
}

/// The programs of a channel that are here.
#[derive(Default)]
struct Listing {
    programs: Vec<Entry>,
    /// The parts that the server has sent, and when. `None` is one that has to come again.
    parts: HashMap<i64, Option<Instant>>,
}

impl Listing {
    /// Puts the programs that the server has for this time in the place of the ones that are here.
    fn put(&mut self, from: i64, until: i64, shows: Vec<Arc<Show>>) {
        let is_new = |entry: &Entry| shows.iter().any(|show| show.item.id == entry.show.item.id);
        self.programs
            .retain(|entry| (entry.end <= from || entry.start >= until) && !is_new(entry));
        self.programs.extend(shows.into_iter().map(|show| Entry {
            start: show.start,
            end: show.end,
            show,
        }));
        self.programs.sort_by_key(|entry| entry.start);
        for n in 1..self.programs.len() {
            let start = self.programs[n].start;
            self.programs[n - 1].end = self.programs[n - 1].end.min(start);
        }
        self.programs.retain(|entry| entry.start < entry.end);
    }

    fn is_known(&self, time: i64) -> bool {
        self.parts.contains_key(&time.div_euclid(PART))
    }

    fn is_fresh(&self, part: i64) -> bool {
        self.parts
            .get(&part)
            .is_some_and(|at| at.is_some_and(|at| at.elapsed() < OLD))
    }

    /// How many programs start before this time or at it.
    fn before(&self, time: i64) -> usize {
        self.programs.partition_point(|entry| entry.start <= time)
    }

    /// The box at this time.
    fn cell(&self, time: i64) -> Cell {
        let next = self.before(time);
        let last = next.checked_sub(1).map(|n| (n, &self.programs[n]));
        if let Some((n, entry)) = last.filter(|(_, entry)| entry.end > time) {
            return Cell {
                start: entry.start,
                end: entry.end,
                program: Some(n),
                is_known: true,
            };
        }
        let is_known = self.is_known(time);
        let step = if is_known { EMPTY } else { HALF_HOUR };
        let start = time.div_euclid(step) * step;
        let end = self.programs.get(next).map_or(i64::MAX, |entry| entry.start);
        Cell {
            start: start.max(last.map_or(i64::MIN, |(_, entry)| entry.end)),
            end: (start + step).min(end),
            program: None,
            is_known,
        }
    }

    fn program(&self, n: usize) -> Option<Cell> {
        let entry = self.programs.get(n)?;
        Some(Cell {
            start: entry.start,
            end: entry.end,
            program: Some(n),
            is_known: true,
        })
    }

    /// The programs that are on the screen between these times.
    fn shown(&self, from: i64, until: i64) -> Range<usize> {
        let start = self.programs.partition_point(|entry| entry.end <= from);
        start..self.programs.partition_point(|entry| entry.start < until).max(start)
    }

    /// The program that is selected when only some programs are there: the one at this time, the next one on the screen,
    /// or the one before.
    fn near(&self, time: i64, from: i64, until: i64) -> Option<Cell> {
        let shown = self.shown(from, until);
        let next = shown.clone().find(|n| self.programs[*n].end > time);
        self.program(next.or(shown.last())?)
    }

    /// The box after this one or before it. `is_whole` says that there are only some programs, with nothing to select
    /// between them.
    fn next(&self, cell: Cell, is_right: bool, is_whole: bool) -> Option<Cell> {
        if !is_whole {
            return Some(self.cell(if is_right { cell.end } else { cell.start - 1 }));
        }
        let at = cell.program?;
        self.program(if is_right { at + 1 } else { at.checked_sub(1)? })
    }
}

/// Where the user is in the time of the guide. `None` is the present, which goes on by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Here {
    /// Where the time on the screen starts, and the selected time.
    from: Option<i64>,
    at: Option<i64>,
    /// The user has gone back to this time. Without that the guide starts at the present.
    first: Option<i64>,
    /// The first row on the screen.
    top: usize,
}

impl Here {
    /// The present can have come past the time where the user has left the guide.
    pub(super) fn start(&self, now: i64) -> i64 {
        self.from.unwrap_or(floor(now)).max(self.first(now))
    }

    fn first(&self, now: i64) -> i64 {
        self.first.map_or(floor(now), |first| first.min(floor(now)))
    }

    /// The selected time. It is on the screen, also when the present has moved on.
    fn time(&self, now: i64, long: i64) -> i64 {
        let start = self.start(now);
        self.at.unwrap_or(now).clamp(start, start + long - 1)
    }

    fn show(&mut self, start: i64, now: i64) {
        self.from = Some(start).filter(|start| *start != floor(now));
    }

    /// Selects a box, and moves the time only as far as it needs to be seen.
    fn select(&mut self, cell: Cell, now: i64, long: i64) {
        let start = self.start(now);
        let part = (cell.end - cell.start).min(HOUR);
        let new = if cell.start < start {
            start.min(floor(cell.end - part)).max(self.first(now))
        } else if cell.start + part > start + long {
            let start = cell.start + part - long;
            (floor(start - 1) + HALF_HOUR).min(floor(cell.start))
        } else {
            start
        };
        self.show(new, now);
        self.at = (!cell.has(now)).then_some(cell.start.max(new));
    }

    /// Goes to a time of another day, or back to the present.
    fn go(&mut self, start: i64, now: i64) {
        let is_now = start == floor(now);
        *self = Self {
            from: (!is_now).then_some(start),
            at: (!is_now).then_some(start),
            first: Some(start).filter(|start| *start < floor(now)),
            top: self.top,
        };
    }
}

/// Where the day starts that has to come next when only some kinds of programs are here: the end of `whole` in this
/// direction is near. `is_last` says that the channel has nothing more in it in this direction. Then the day has the time
/// on the screen at its other end.
fn next_day(here: &Here, whole: &Range<i64>, now: i64, long: i64, is_right: bool, is_last: bool) -> Option<i64> {
    let (start, first) = (here.start(now), here.first(now));
    let around = floor(start - 2 * long).max(first);
    let ends = if is_right {
        whole.end >= floor(now) + LAST
    } else {
        whole.start <= first
    };
    let is_near = if is_right {
        start + 2 * long > whole.end
    } else {
        start < whole.start + long
    };
    let before = (floor(start + long - browse::GUIDE_DAY) + HALF_HOUR).max(first);
    match is_right {
        _ if ends => None,
        _ if is_near => Some(around),
        true => Some(start).filter(|day| is_last && *day > whole.start),
        false => Some(before).filter(|day| is_last && *day < whole.start),
    }
}

/// The day that takes the place of `day` when that one ends on the screen, because the time also goes on without a key.
fn day_after(here: &Here, day: &Range<i64>, now: i64, long: i64) -> Option<i64> {
    let is_over = here.start(now) + long > day.end;
    next_day(here, day, now, long, true, false).filter(|_| is_over)
}

/// Adds a picture that is on the screen now. Returns one that was there before the last few.
fn older(pictures: &mut Vec<Arc<str>>, new: Arc<str>) -> Option<Arc<str>> {
    const LAST_FEW: usize = 8;
    if pictures.last() == Some(&new) {
        return None;
    }
    pictures.retain(|known| *known != new);
    pictures.push(new);
    (pictures.len() > LAST_FEW).then(|| pictures.remove(0))
}

/// Some channels, and the part of their programs.
type Asked = (Vec<String>, i64);

/// The programs that are here, and what the guide waits for.
#[derive(Default)]
pub(super) struct Guide {
    listings: HashMap<String, Listing>,
    /// The time that is here for all channels when only some kinds of programs are shown.
    whole: Option<Range<i64>>,
    /// The kinds that the programs belong to.
    kinds: Vec<&'static str>,
    /// What the server is asked for, and since when.
    asked: Option<(Asked, Instant)>,
    task: Option<Task<()>>,
    /// The connections for that. A request that nobody waits for any more ends with them.
    loader: Option<Client>,
    request: Option<ahead::Search>,
    /// The last answer was an error, and what the app has said about it.
    has_failed: bool,
    error: String,
    failed_at: Option<Instant>,
    finish: Option<(u64, Rc<[Style; 3]>)>,
    /// The pictures of the programs that were selected last. They stay decoded.
    pictures: Vec<Arc<str>>,
    /// The program or channel whose list is open.
    pub(super) chosen: Option<timers::Chosen>,
    /// The recording that the app asks about: its id, and what is said about it.
    pub(super) timer: Option<(String, String)>,
    /// When a message came that something is not recorded any more.
    pub(super) canceled: Option<Instant>,
    /// The last order to record something or to cancel it.
    pub(super) order: Option<Task<()>>,
}

impl Guide {
    /// Everything has to come again. What is here stays until then.
    pub(super) fn renew(&mut self) {
        (self.asked, self.task, self.has_failed, self.failed_at) = (None, None, false, None);
        // The computer can have been asleep, and then its connections are dead.
        (self.request, self.loader) = (None, None);
        for listing in self.listings.values_mut() {
            listing.parts.values_mut().for_each(|at| *at = None);
        }
    }

    fn is_waiting(&self) -> bool {
        self.failed_at.is_some_and(|at| at.elapsed() < AGAIN)
    }

    /// Takes the programs of some channels.
    fn put(&mut self, ids: &[String], from: i64, until: i64, shows: Vec<Show>) {
        let mut new: HashMap<String, Vec<Arc<Show>>> = ids.iter().map(|id| (id.clone(), Vec::new())).collect();
        for show in shows {
            if let Some(programs) = show.item.channel_id.as_ref().and_then(|id| new.get_mut(id)) {
                programs.push(Arc::new(show));
            }
        }
        for (id, programs) in new {
            self.listings.entry(id).or_default().put(from, until, programs);
        }
    }

    /// The entry with this program, which can have a recording by now.
    pub(super) fn find(&self, channel: &str, id: &str) -> Option<Arc<Show>> {
        let programs = &self.listings.get(channel)?.programs;
        let entry = programs.iter().find(|entry| entry.show.item.id == id)?;
        Some(entry.show.clone())
    }
}

/// The rows of the guide by their places in the list of the channels.
pub(crate) enum Rows {
    All(usize),
    Some(Vec<usize>),
}

impl Rows {
    /// The channels with a program that is shown. The first one here is at the place `offset` of the list.
    fn some(channels: &[Item], offset: usize, is_shown: impl Fn(&Item) -> bool) -> Self {
        let places = (offset..).zip(channels);
        Self::Some(
            places
                .filter(|(_, channel)| is_shown(channel))
                .map(|(n, _)| n)
                .collect(),
        )
    }

    pub(crate) fn len(&self) -> usize {
        match self {
            Self::All(count) => *count,
            Self::Some(rows) => rows.len(),
        }
    }

    pub(crate) fn channel(&self, row: usize) -> Option<usize> {
        match self {
            Self::All(count) => Some(row).filter(|row| row < count),
            Self::Some(rows) => rows.get(row).copied(),
        }
    }

    /// The places from the channel of the first one of these rows to the one of the last.
    pub(crate) fn channels(&self, rows: Range<usize>) -> Range<usize> {
        let last = rows.end.min(self.len()).checked_sub(1);
        let ends = self.channel(rows.start).zip(last.and_then(|row| self.channel(row)));
        ends.map_or(0..0, |(first, last)| first..last + 1)
    }

    /// The row of this channel, or the next one if it has none.
    fn find(&self, channel: usize) -> usize {
        let row = match self {
            Self::All(_) => channel,
            Self::Some(rows) => rows.partition_point(|row| *row < channel),
        };
        row.min(self.len().saturating_sub(1))
    }
}

/// Where the parts of the page start, from above, and how many rows are complete on the screen.
struct Layout {
    chips: f32,
    top: f32,
    rows: usize,
    /// With a large interface there is only room for the name and the time of the program.
    is_small: bool,
}

impl Layout {
    fn new(bottom: f32) -> Self {
        let is_small = bottom < 800.;
        let (chips, top) = if is_small { (196., 348.) } else { (299., 480.) };
        let rows = ((bottom - top + STEP - BOX) / STEP).max(1.) as usize;
        Self {
            chips,
            top,
            rows,
            is_small,
        }
    }
}

/// How much of its usual space a row of buttons has, so that it fits into `room`. The names take so much of it, with the
/// button that has only an icon. One group stands apart.
fn squeeze(names: f32, count: usize, room: f32) -> f32 {
    /// The name and the spaces of a button end at whole dots, which can take this much more.
    const ROUNDED: f32 = 3.;
    let [pad, gap, apart] = CHIP;
    let space = (count - 1) as f32 * (2. * pad + gap) + apart;
    ((room - names - ROUNDED * count as f32) / space).clamp(0.4, 1.)
}

/// The first row on the screen, so that the selected one is there too.
fn first_row(top: usize, row: usize, shown: usize, total: usize) -> usize {
    let most = total.saturating_sub(shown);
    top.min(row).max((row + 1).saturating_sub(shown)).min(most)
}

/// The channels whose part is asked for next: the ones on the screen, then the ones around them, and at last the next
/// part for the ones on the screen.
fn wanted(
    listings: &HashMap<String, Listing>,
    shown: &[String],
    around: &[String],
    parts: Range<i64>,
) -> Option<Asked> {
    let missing = |ids: &[String], part: i64| {
        let ids = ids.iter();
        let ids = ids.filter(|id| !listings.get(*id).is_some_and(|listing| listing.is_fresh(part)));
        ids.cloned().collect::<Vec<_>>()
    };
    let find = |ids: &[String], parts: Range<i64>, others: &[String]| {
        parts.into_iter().find_map(|part| {
            let mut missing_ids = missing(ids, part);
            if missing_ids.is_empty() {
                return None;
            }
            missing_ids.extend(missing(others, part));
            Some((missing_ids, part))
        })
    };
    let next = parts.end..parts.end + 1;
    find(shown, parts.clone(), around)
        .or_else(|| find(around, parts, &[]))
        .or_else(|| find(shown, next, around))
}

/// Whether the request that is on its way comes before the next one. That one only takes its place if it is for the
/// screen and the other one is not.
fn comes_first(asked: &Asked, next: &Asked, shown: &[String], parts: &Range<i64>) -> bool {
    let is_for_screen = |(ids, part): &Asked| parts.contains(part) && shown.iter().any(|id| ids.contains(id));
    is_for_screen(asked) || !is_for_screen(next)
}

/// Keeps the parts that are close to the screen.
fn trim(listings: &mut HashMap<String, Listing>, near: &[String], parts: Range<i64>) {
    let parts = parts.start - 2..parts.end + 2;
    listings.retain(|id, _| near.contains(id));
    for listing in listings.values_mut() {
        listing.parts.retain(|part, _| parts.contains(part));
        listing
            .programs
            .retain(|entry| entry.end > parts.start * PART && entry.start < parts.end * PART);
    }
}

/// The boxes of a row for a phone. The times without a program that follow each other are one box. `is_short` leaves out
/// what comes after the first program behind the first box.
fn slots(listing: &Listing, cells: impl Iterator<Item = Cell>, is_short: bool) -> Vec<Slot> {
    let mut slots: Vec<Slot> = Vec::new();
    for cell in cells {
        let is_empty = |last: &&mut Slot| last.show.is_none() && last.is_known == cell.is_known;
        match slots.last_mut().filter(is_empty).filter(|_| cell.program.is_none()) {
            Some(last) => last.end = cell.end,
            None => slots.push(Slot {
                start: cell.start,
                end: cell.end,
                show: cell.program.map(|n| listing.programs[n].show.clone()),
                is_known: cell.is_known,
            }),
        }
        if is_short && slots.len() > 1 && cell.program.is_some() {
            break;
        }
    }
    slots
}

/// How a box looks.
#[derive(Clone, Copy, Hash, PartialEq)]
enum Look {
    Over,
    Running,
    Later,
    /// A time without a program, and one that the server has not sent yet.
    Empty,
    Waiting,
}

/// What a row shows, in seconds from the start of the time on the screen.
#[derive(Hash)]
struct Painted {
    number: SharedString,
    name: SharedString,
    boxes: Vec<PaintedBox>,
}

#[derive(Hash)]
struct PaintedBox {
    from: i64,
    until: i64,
    name: SharedString,
    look: Look,
    is_selected: bool,
    /// The server records it, now or later.
    has_timer: bool,
}

/// "20:30 to 21:30", with the day if it is another one.
pub(crate) fn when(start: i64, end: i64, now: i64) -> String {
    let zone = TimeZone::system();
    let local = |time: i64| Timestamp::from_second(time).unwrap_or_default().to_zoned(zone.clone());
    let clock = clock_format();
    let (start, end, today) = (local(start), local(end), local(now).date());
    let (from, until) = (start.strftime(clock).to_string(), end.strftime(clock).to_string());
    if start.date() == today || (start.date() < today && end.date() >= today) {
        return t!("%{first} to %{last}", first = from, last = until);
    }
    let day = language::date(start.date(), t!("%a, %b %d"));
    t!("%{day}, %{first} to %{last}", day = day, first = from, last = until)
}

/// The name of the day of this time.
pub(crate) fn day_name(time: i64, now: i64) -> String {
    let zone = TimeZone::system();
    let local = |time: i64| Timestamp::from_second(time).unwrap_or_default().to_zoned(zone.clone());
    let (day, today) = (local(time), local(now));
    match (day.date() - today.date()).get_days() {
        0 => t!("Today").into(),
        1 => t!("Tomorrow").into(),
        -1 => t!("Yesterday").into(),
        _ => language::date(day.date(), t!("%a, %b %d")),
    }
}

/// The same time of day on the day that is so many days after today.
pub(super) fn on_day(time: i64, days: i64, now: i64) -> Option<i64> {
    let zone = TimeZone::system();
    let local = |time: i64| Some(Timestamp::from_second(time).ok()?.to_zoned(zone.clone()));
    let day = local(now)?.date().checked_add(jiff::Span::new().days(days)).ok()?;
    let time = day.to_datetime(local(time)?.time()).to_zoned(zone.clone()).ok()?;
    Some(floor(time.timestamp().as_second()))
}

pub(crate) fn now() -> i64 {
    Timestamp::now().as_second()
}

impl Desktop {
    /// How much time is on the screen, in seconds.
    fn tv_guide_long(&self) -> i64 {
        if !is_tv() {
            return self.phone.guide_long();
        }
        (((self.tv.screen.0 - TIME) / MINUTE).max(60.) * 60.) as i64
    }

    /// Whether the guide shows some kinds of programs only.
    pub(super) fn tv_guide_has_kinds(&self) -> bool {
        matches!(self.page, Page::Guide(_)) && !browse::guide_kinds(&self.store.get().ui).is_empty()
    }

    fn tv_guide_rows(&self, now: i64) -> Rows {
        let start = self.tv.place.guide.start(now);
        self.tv_guide_rows_from(start, start + self.tv_guide_long())
    }

    /// The channels with something to show between two times. Without a kind of programs that is all of them.
    pub(crate) fn tv_guide_rows_from(&self, start: i64, until: i64) -> Rows {
        if !self.tv_guide_has_kinds() {
            return Rows::All(self.tv_total());
        }
        let channels = self.content.rows.first().map_or(&[][..], |(_, items)| items);
        let is_shown = |channel: &Item| {
            let listing = self.tv.guide.listings.get(&channel.id);
            listing.is_some_and(|listing| !listing.shown(start, until).is_empty())
        };
        Rows::some(channels, self.offset, is_shown)
    }

    pub(super) fn tv_guide_has_rows(&self) -> bool {
        self.tv_guide_rows(now()).len() > 0
    }

    /// The selected box in the row of this channel.
    fn tv_guide_cell(&self, channel: Option<&Item>, now: i64) -> Option<Cell> {
        let (here, long) = (&self.tv.place.guide, self.tv_guide_long());
        let (start, time) = (here.start(now), here.time(now, long));
        let listing = channel.and_then(|channel| self.tv.guide.listings.get(&channel.id));
        if self.tv_guide_has_kinds() {
            return listing?.near(time, start, start + long);
        }
        Some(listing.map_or_else(|| Listing::default().cell(time), |listing| listing.cell(time)))
    }

    fn tv_guide_show(&self, channel: &Item, cell: Cell) -> Option<Arc<Show>> {
        let listing = self.tv.guide.listings.get(&channel.id)?;
        Some(listing.programs[cell.program?].show.clone())
    }

    pub(super) fn tv_guide_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (now, repeats) = (now(), self.tv.repeats(key));
        let rows = self.tv_guide_rows(now);
        // A key that is held moves faster and faster, as in a library.
        let steps = (1 + repeats / 8).min(6);
        let row = rows.find(self.tv.place.at);
        let to = match key {
            "up" if row > 0 => row.saturating_sub(steps),
            "down" if row + 1 < rows.len() => (row + steps).min(rows.len() - 1),
            "up" if repeats == 0 => {
                if !self.tv_enter_chips() {
                    self.tv_leave(false, window, cx);
                }
                return;
            }
            "down" if repeats == 0 => return self.tv_leave(true, window, cx),
            "left" | "right" => {
                let is_right = key == "right";
                let has_moved = (0..steps).take_while(|_| self.tv_guide_step(is_right, now)).count() > 0;
                if has_moved {
                    // Other channels have programs of these kinds at another time, and the selected one stays where it is.
                    let above = row.saturating_sub(self.tv.place.guide.top);
                    let row = self.tv_guide_rows(now).find(self.tv.place.at);
                    self.tv.place.guide.top = row.saturating_sub(above);
                }
                let has_more = self.tv_guide_extend(is_right, !has_moved, now, cx);
                if !has_moved && !is_right && repeats == 0 && !has_more {
                    self.tv_open_menu();
                }
                return;
            }
            "enter" => return self.tv_guide_enter(window, cx),
            _ => return,
        };
        if let Some(channel) = rows.channel(to) {
            self.tv.place.at = channel;
            self.tv_fill(cx);
        }
    }

    /// Selects the program after the selected one or before it. Says whether there is one.
    fn tv_guide_step(&mut self, is_right: bool, now: i64) -> bool {
        let (long, has_kinds) = (self.tv_guide_long(), self.tv_guide_has_kinds());
        let channel = self.tv_item(self.tv.place.at);
        let Some(cell) = self.tv_guide_cell(channel, now) else {
            return false;
        };
        let listing = channel.and_then(|channel| self.tv.guide.listings.get(&channel.id));
        let next = match listing {
            Some(listing) => listing.next(cell, is_right, has_kinds),
            None => Listing::default().next(cell, is_right, has_kinds),
        };
        let here = &mut self.tv.place.guide;
        let limits = here.first(now)..floor(now) + LAST;
        let next = next.filter(|next| next.end > limits.start && next.start < limits.end);
        if let Some(next) = next {
            here.select(next, now, long);
        }
        next.is_some()
    }

    /// Loads the page for another day when only some kinds of programs are here and there are too few of them in this
    /// direction. Says whether more can come.
    fn tv_guide_extend(&mut self, is_right: bool, is_last: bool, now: i64, cx: &mut Context<Self>) -> bool {
        let (here, long) = (&self.tv.place.guide, self.tv_guide_long());
        let whole = self.tv.guide.whole.as_ref();
        let Some(day) = whole.and_then(|whole| next_day(here, whole, now, long, is_right, is_last)) else {
            return false;
        };
        let is_asked = self.request.as_ref().is_some_and(|request| !request.is_ready());
        if !is_asked && !self.tv.guide.is_waiting() {
            let has_failed = self.tv.has_failed;
            self.page = Page::Guide(day);
            self.refresh(cx);
            // After a second error the next key does not ask again at once.
            self.tv.guide.failed_at = has_failed.then(Instant::now);
        }
        true
    }

    /// Runs once a minute. Without an answer it tries again.
    pub(crate) fn tv_follow_guide(&mut self, window: &Window) {
        if !matches!(self.page, Page::Guide(_)) || self.live_is_busy(window) {
            return;
        }
        let (here, long) = (&self.tv.place.guide, self.tv_guide_long());
        let whole = self.tv.guide.whole.as_ref();
        if let Some(day) = whole.and_then(|whole| day_after(here, whole, now(), long)) {
            self.page = Page::Guide(day);
            self.live_soon();
        }
    }

    /// The page loads another day than before if that one is over by now.
    pub(super) fn tv_guide_go_on(&mut self) {
        let Page::Guide(start) = self.page else { return };
        let day = start..start + browse::GUIDE_DAY;
        let next = day_after(&self.tv.place.guide, &day, now(), self.tv_guide_long());
        if let Some(day) = next.filter(|_| self.tv_guide_has_kinds()) {
            self.page = Page::Guide(day);
        }
    }

    /// Whether the server has sent the time on the screen, or an error. Only then an empty guide means something.
    fn tv_guide_is_here(&self, start: i64) -> bool {
        let whole = self.tv.guide.whole.as_ref();
        self.tv.has_failed || whole.is_none_or(|whole| whole.contains(&start))
    }

    /// Plays what is on now, and shows what can be done with the other programs.
    fn tv_guide_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = now();
        let Some(channel) = self.tv_item(self.tv.place.at).cloned() else {
            return;
        };
        match self.tv_guide_cell(Some(&channel), now) {
            Some(cell) if cell.has(now) => self.tv_watch(channel, window, cx),
            Some(_) => self.tv_open_channel(channel, cx),
            None => {}
        }
    }

    /// The selected program of the guide.
    pub(super) fn tv_guide_selected(&self) -> Option<Arc<Show>> {
        let channel = self.tv_item(self.tv.place.at)?;
        self.tv_guide_show(channel, self.tv_guide_cell(Some(channel), now())?)
    }

    pub(crate) fn tv_watch(&mut self, mut channel: Item, window: &mut Window, cx: &mut Context<Self>) {
        let now = now();
        let listing = self.tv.guide.listings.get(&channel.id);
        // Another page than the guide has a newer answer.
        if channel.current_program.is_none()
            && let Some(entry) = listing.and_then(|listing| listing.programs.get(listing.cell(now).program?))
        {
            channel.current_program = Some(Box::new(entry.show.item.clone()));
        }
        self.play_queue(vec![channel], Default::default(), window, cx);
    }

    /// Goes to another time. The selection stays on its button above the guide.
    pub(crate) fn tv_guide_go(&mut self, start: i64, cx: &mut Context<Self>) {
        let now = now();
        self.tv.place.guide.go(start, now);
        // A finger takes many small steps.
        let is_here = |whole: &Range<i64>| whole.start <= start && start + self.tv_guide_long() <= whole.end;
        let is_here = !is_tv() && self.tv.guide.whole.as_ref().is_some_and(is_here);
        if self.tv_guide_has_kinds() && !is_here {
            self.tv_guide_reload(cx);
        }
    }

    /// Loads the guide again for the time that is on the screen.
    pub(crate) fn tv_guide_reload(&mut self, cx: &mut Context<Self>) {
        let here = Here {
            top: 0,
            ..self.tv.place.guide
        };
        self.page = Page::Guide(here.start(now()));
        self.offset = 0;
        self.tv_reload(cx);
        self.tv.place.guide = here;
    }

    pub(crate) fn tv_guide_start(&self) -> i64 {
        self.tv.place.guide.start(now())
    }

    /// Asks for the programs of the rows on a phone, which are `shown` from the row `top` on.
    pub(crate) fn tv_guide_show_rows(
        &mut self,
        rows: &Rows,
        top: usize,
        shown: usize,
        now: i64,
        cx: &mut Context<Self>,
    ) {
        self.tv.place.guide.top = top;
        self.tv_guide_fill(rows, shown, now, cx);
    }

    /// The boxes of a row between two times. With a kind of programs there is nothing between them.
    fn tv_guide_cells<'a>(&self, listing: &'a Listing, start: i64, until: i64) -> impl Iterator<Item = Cell> + use<'a> {
        let has_kinds = self.tv_guide_has_kinds();
        let shown = if has_kinds { listing.shown(start, until) } else { 0..0 };
        let cell = move |time: i64| (!has_kinds && time < until).then(|| listing.cell(time));
        let cells = std::iter::successors(cell(start), move |last| cell(last.end));
        shown.filter_map(|n| listing.program(n)).chain(cells)
    }

    /// The same for a phone, with the programs. `is_short` is for a row that has the first two only.
    pub(crate) fn tv_guide_slots(&self, channel: Option<&Item>, start: i64, until: i64, is_short: bool) -> Vec<Slot> {
        let empty = Listing::default();
        let listing = channel.and_then(|channel| self.tv.guide.listings.get(&channel.id));
        let listing = listing.unwrap_or(&empty);
        slots(listing, self.tv_guide_cells(listing, start, until), is_short)
    }

    /// What stands in the place of a program that is not there.
    pub(crate) fn tv_guide_word(&self, is_known: bool) -> &'static str {
        match is_known {
            true => t!("No listings"),
            false if self.tv.guide.has_failed => t(NOT_LOADED),
            false => t!("Loading..."),
        }
    }

    /// Why the guide has no rows, once that is certain.
    pub(crate) fn tv_guide_lack(&self, has_rows: bool) -> Option<&'static str> {
        let is_done = self.tv.is_complete || self.tv.has_failed;
        let is_empty = is_done && !has_rows && self.tv_guide_is_here(self.tv_guide_start());
        is_empty.then(|| {
            let chosen = &self.settings.ui.guide_categories;
            if self.tv.has_failed {
                t(NOT_LOADED)
            } else if self.tv_guide_has_kinds() {
                t!("Nothing of this kind at this time")
            } else if chosen.iter().any(|c| c == browse::GUIDE_FAVORITES) {
                t!("No channel is a favorite yet")
            } else {
                t!("No channels")
            }
        })
    }

    /// Takes the programs that have come with the page.
    pub(super) fn tv_take_programs(&mut self, content: &mut Content) {
        let Page::Guide(from) = self.page else { return };
        let kinds = browse::guide_kinds(&self.store.get().ui);
        let guide = &mut self.tv.guide;
        if !kinds.is_empty() || kinds != guide.kinds {
            guide.listings.clear();
            guide.whole = None;
        }
        guide.kinds = kinds;
        if guide.kinds.is_empty() {
            return;
        }
        let until = from + browse::GUIDE_DAY;
        let channels = content.rows.iter().flat_map(|(_, items)| items);
        let ids: Vec<_> = channels.map(|channel| channel.id.clone()).collect();
        let shows = std::mem::take(&mut content.programs).into_iter().filter_map(Show::new);
        guide.put(&ids, from, until, shows.collect());
        guide.whole = Some(from..until);
    }

    /// Asks for the programs on the screen that are not here, one part after the other.
    fn tv_guide_fill(&mut self, rows: &Rows, shown: usize, now: i64, cx: &mut Context<Self>) {
        /// A request for channels that the user has left makes room for another one after this time.
        const LEFT_AFTER: Duration = Duration::from_millis(300);
        if self.tv_guide_has_kinds() || self.tv.guide.is_waiting() {
            return;
        }
        let (start, top) = (self.tv.place.guide.start(now), self.tv.place.guide.top);
        let ids = |range: Range<usize>| {
            let items = range.filter_map(|row| self.tv_item(rows.channel(row)?));
            items.map(|channel| channel.id.clone()).collect::<Vec<_>>()
        };
        let here = ids(top..top + shown);
        let mut around = ids(top + shown..top + 2 * shown);
        around.extend(ids(top.saturating_sub(shown)..top));
        let parts = start.div_euclid(PART)..(start + self.tv_guide_long() - 1).div_euclid(PART) + 1;
        let Some(wanted) = wanted(&self.tv.guide.listings, &here, &around, parts.clone()) else {
            return;
        };
        let asked = self.tv.guide.asked.as_ref();
        if asked.is_some_and(|(asked, at)| at.elapsed() < LEFT_AFTER || comes_first(asked, &wanted, &here, &parts)) {
            return;
        }
        let Some(client) = self.client.clone() else { return };
        let kept = ids(top.saturating_sub(4 * shown)..top + 5 * shown);
        trim(&mut self.tv.guide.listings, &kept, parts);
        self.tv.guide.asked = Some((wanted.clone(), Instant::now()));
        let (wanted, part) = wanted;
        let (from, until) = (part * PART, (part + 1) * PART);
        let guide = &mut self.tv.guide;
        let client = ahead::Search::start(&mut guide.request, &mut guide.loader, &client);
        let task = cx.background_spawn(async move {
            let time = |time: i64| Timestamp::from_second(time).unwrap_or_default().to_string();
            let programs = client.live_programs(&wanted, &time(from), &time(until), "")?;
            Result::Ok((wanted, programs.into_iter().filter_map(Show::new).collect()))
        });
        self.tv.guide.task = Some(cx.spawn(async move |this, cx| {
            let answer = task.await;
            let has_failed = answer.is_err();
            let _ = this.update(cx, |app, cx| {
                let guide = &mut app.tv.guide;
                guide.asked = None;
                if let Some(request) = &mut guide.request {
                    request.is_done = true;
                }
                let was_failing = std::mem::replace(&mut guide.has_failed, has_failed);
                match answer {
                    Ok((ids, shows)) => {
                        guide.put(&ids, from, until, shows);
                        for id in ids {
                            let parts = &mut guide.listings.entry(id).or_default().parts;
                            parts.insert(part, Some(Instant::now()));
                        }
                        // On a TV it goes away by itself.
                        if was_failing && !is_tv() && app.notice == guide.error {
                            app.notice.clear();
                        }
                    }
                    Err(e) => {
                        guide.failed_at = Some(Instant::now());
                        if !was_failing {
                            guide.error = e.to_string();
                            app.notice.clone_from(&guide.error);
                        }
                    }
                }
                cx.notify();
            });
            if has_failed {
                cx.background_executor().timer(AGAIN).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            }
        }));
    }

    /// The chips above the guide and above the recordings.
    pub(super) fn tv_live_chips(&self) -> Vec<Chip> {
        match self.page {
            Page::Guide(_) => {
                let kinds = (0..browse::GUIDE_CATEGORIES.len()).map(Chip::Kind);
                let kinds = [Chip::Everything, Chip::Favorites].into_iter().chain(kinds);
                kinds.chain([Chip::Day, Chip::Live]).collect()
            }
            Page::Timers(_) => vec![Chip::Timers(false), Chip::Timers(true)],
            _ => Vec::new(),
        }
    }

    pub(super) fn tv_press_live_chip(&mut self, chip: Chip, cx: &mut Context<Self>) {
        let name = match chip {
            Chip::Day => return self.tv_open_list(Kind::Day, cx),
            Chip::Live => return self.tv_open_list(Kind::Live, cx),
            Chip::Timers(is_series) => {
                self.page = Page::Timers(is_series);
                self.offset = 0;
                return self.tv_reload(cx);
            }
            Chip::Favorites => browse::GUIDE_FAVORITES,
            Chip::Kind(n) => browse::GUIDE_CATEGORIES[n].0,
            _ => "",
        };
        self.tv_guide_choose(name, cx);
    }

    /// Shows a kind of programs or the favorites, or does not any more. An empty name shows all.
    pub(crate) fn tv_guide_choose(&mut self, name: &'static str, cx: &mut Context<Self>) {
        self.store.update(|s| {
            let chosen = &mut s.ui.guide_categories;
            if name.is_empty() {
                chosen.clear();
            } else if chosen.iter().any(|c| c == name) {
                chosen.retain(|c| c != name);
            } else {
                chosen.push(name.into());
            }
        });
        self.tv_guide_reload(cx);
    }

    /// The name of a chip, and whether it is on.
    pub(super) fn tv_live_chip(&self, chip: Chip) -> (Option<IconName>, String, bool) {
        let chosen = &self.settings.ui.guide_categories;
        let has = |name: &str| chosen.iter().any(|c| c == name);
        let now = now();
        match chip {
            Chip::Favorites => (None, t!("Favorites").into(), has(browse::GUIDE_FAVORITES)),
            Chip::Kind(n) => {
                let (name, label) = browse::GUIDE_CATEGORIES[n];
                (None, t(label).into(), has(name))
            }
            Chip::Day => {
                let start = self.tv.place.guide.start(now);
                (None, day_name(start, now), start != floor(now))
            }
            Chip::Live => (Some(IconName::Ellipsis), String::new(), false),
            Chip::Timers(is_series) => {
                let name = if is_series {
                    t!("Series recordings")
                } else {
                    t!("Schedule")
                };
                (None, name.into(), self.page == Page::Timers(is_series))
            }
            _ => {
                let is_any = has(browse::GUIDE_FAVORITES) || self.tv_guide_has_kinds();
                (None, t!("All channels").into(), !is_any)
            }
        }
    }

    /// How the theme wants the boxes and the names of the channels to look.
    fn tv_guide_finish(&mut self) -> Rc<[Style; 3]> {
        let (look, paint) = (self.tv.look, self.tv.paint);
        if let Some((_, finish)) = self.tv.guide.finish.as_ref().filter(|(known, _)| *known == look) {
            return finish.clone();
        }
        let of = |strength: f32, parts: &[&'static str]| {
            let ground = paint.dim(strength);
            let base = StyleRefinement::default().rounded(u(12.)).bg(ground);
            let mut look = parts.iter().fold(base, |look, part| self.styles.look(look, part));
            let light = lightness(&look, paint.paper.l);
            readable(&mut look.text, light);
            // Some themes have only lines between the programs.
            if solid(&look).is_none_or(|color| color.a < 0.03) {
                look = look.bg(ground);
            }
            let mut style = Style::default();
            style.refine(&look);
            style.box_shadow = Vec::new();
            style
        };
        let finish = Rc::new([of(0.08, &PROGRAM), of(0.17, &RUNNING), of(0., &[CHANNEL])]);
        self.tv.guide.finish = Some((look, finish.clone()));
        finish
    }

    /// What stands about the selected program at the top.
    fn tv_guide_words(&self, channel: &Item, cell: Cell, now: i64) -> Words {
        let show = self.tv_guide_show(channel, cell);
        let Some(show) = show else {
            let text = self.tv_guide_word(cell.is_known);
            return Words {
                name: channel.name.clone(),
                facts: vec![Fact::Text(text.into())],
                ..Default::default()
            };
        };
        let mut facts = vec![
            Fact::Long(channel.name.clone()),
            Fact::Text(when(show.start, show.end, now)),
        ];
        if (show.start..show.end).contains(&now) {
            facts.push(Fact::Text(t!("%{time} left", time = length((show.end - now) as f64))));
        }
        facts.extend(show.state(now).map(|text| Fact::Text(text.into())));
        facts.extend(show.episode().map(Fact::Long));
        Words {
            name: show.item.name.clone(),
            facts,
            plot: plot(&show.item),
            ..Default::default()
        }
    }

    pub(super) fn tv_guide(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let paint = self.tv.paint;
        let (screen, bottom) = self.tv.screen;
        let (now, long) = (now(), self.tv_guide_long());
        let start = self.tv.place.guide.start(now);
        let lack = self.tv_guide_lack(self.tv_guide_has_rows());
        let is_empty = lack.is_some();
        if is_empty && self.tv.place.spot == Spot::Cards {
            self.tv_enter_chips();
        }
        let rows = self.tv_guide_rows(now);
        let layout = Layout::new(bottom);
        let shown = layout.rows;
        let row = rows.find(self.tv.place.at);
        let top = first_row(self.tv.place.guide.top, row, shown, rows.len());
        self.tv.place.guide.top = top;
        if let Some(channel) = rows.channel(row) {
            self.tv.place.at = channel;
        }
        self.tv_guide_fill(&rows, shown, now, cx);
        let finish = self.tv_guide_finish();

        let channel = self.tv_item(self.tv.place.at).filter(|_| rows.len() > 0);
        let cell = channel.and_then(|_| self.tv_guide_cell(channel, now));
        let words = channel.zip(cell);
        let words = words.map(|(channel, cell)| self.tv_guide_words(channel, cell, now));
        let words = words.map(|words| Words {
            plot: if layout.is_small { String::new() } else { words.plot },
            ..words
        });
        let beside = if layout.is_small { CLOCK } else { PICTURE };
        let width = (screen - LEFT - RIGHT - beside - 40.).min(980.);
        let words = words.map(|words| {
            let space = Space {
                top: 59.,
                width,
                height: layout.chips - 9.,
                size: 48.,
                small: 34.,
                most: 38,
                gaps: [20., 17.],
                lines: 2,
                inset: 0.,
            };
            self.tv_words(words, space, width + 20., cx)
        });
        let show = channel
            .zip(cell)
            .and_then(|(channel, cell)| self.tv_guide_show(channel, cell));
        let show = show.filter(|show| !show.item.image_tags.is_empty() || !show.item.backdrop_image_tags.is_empty());
        let picture = channel.filter(|_| !layout.is_small).map(|channel| {
            let cards = Cards {
                width: PICTURE,
                gap: 0.,
                text: 0.,
                ..Cards::of(Shape::Wide)
            };
            let item = show.as_ref().map_or(channel, |show| &show.item);
            let url = self.tv_art(item, &cards, window);
            let row = Row {
                n: usize::MAX,
                seat: Seat::Still,
                items: vec![Some(item)],
                selected: None,
                cards,
                left: 0.,
            };
            let picture = self.tv_cards(row, window, cx);
            let picture = div().absolute().right(u(RIGHT)).top(u(PICTURE_TOP)).child(picture);
            (picture, url)
        });
        let (picture, url) = picture.unzip();
        self.tv_guide_drop_picture(url.flatten(), cx);
        let page = div()
            .size_full()
            .child(div().absolute().left(u(LEFT)).top_0().children(words))
            .children(picture)
            .child(self.tv_guide_chips(&layout, cx));
        if let Some(text) = lack {
            let line = div().absolute().left(u(LEFT)).top(u(layout.top + 20.));
            let line = line.text_size(u(32.)).line_height(u(44.)).text_color(paint.dim(0.6));
            return page.child(line.child(text));
        }

        let width = screen - TIME;
        let times = self.tv_part(("guide-time", 0), key((start, long)), (width, 36.), cx, || {
            move |app, _, _| app.tv_guide_times(start, long)
        });
        let is_selecting = self.tv_selects(Spot::Cards);
        let on_screen: Vec<_> = (top..top + shown)
            .map(|n| rows.channel(n).map(|channel| (channel, self.tv_item(channel))))
            .collect();
        let digits = on_screen
            .iter()
            .flatten()
            .filter_map(|(_, channel)| channel.as_ref()?.channel_number.as_ref());
        let digits = digits.map(|number| number.chars().count()).max().unwrap_or(1);
        // Room for the longest number on the screen.
        let names = 20. + (digits as f32 * 17.).max(26.);
        let is_loading = !is_empty && rows.len() == 0;
        let mut lines = Vec::new();
        for (n, line) in on_screen.into_iter().enumerate() {
            let (channel, item) = match line {
                Some((channel, item)) => (channel, item),
                None if is_loading => (n, None),
                None => break,
            };
            let is_here = is_selecting && n + top == row;
            let painted = self.tv_guide_painted(item, is_here, now, start, long);
            let key = key((&painted, names.to_bits(), long, channel));
            let finish = finish.clone();
            // A row keeps its part while the page scrolls, so only the new ones are drawn.
            let slot = (top + n) % (shown + 1);
            let line = self.tv_part(("guide", slot), key, (screen - LEFT, BOX), cx, || {
                let painted = Rc::new(painted);
                move |_, _, cx| {
                    let (painted, finish) = (painted.clone(), finish.clone());
                    let paint = move |row: Bounds<Pixels>, _: (), window: &mut Window, cx: &mut App| {
                        painted.paint(row, names, &finish, &paint, window, cx);
                    };
                    div()
                        .size_full()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |app, event: &MouseDownEvent, window, cx| {
                                let x = event.position.x / window.rem_size() * 32.;
                                app.tv_press_guide(channel, x, window, cx);
                                cx.notify();
                            }),
                        )
                        .child(canvas(|_, _, _| (), paint).size_full())
                        .into_any_element()
                }
            });
            lines.push(
                div()
                    .absolute()
                    .left(u(LEFT))
                    .top(u(layout.top + n as f32 * STEP))
                    .child(line),
            );
        }
        let mark = (start..start + long).contains(&now).then(|| {
            let mark = div().absolute().left(u(TIME + (now - start) as f32 / 60. * MINUTE));
            mark.top(u(layout.top - 14.))
                .w(u(4.))
                .h(u(12.))
                .rounded(u(2.))
                .bg(paint.accent)
        });
        page.child(div().absolute().left(u(TIME)).top(u(layout.top - 46.)).child(times))
            .children(lines)
            .children(mark)
    }

    /// Drops the decoded picture of a program that was selected before the last few. A long way through the guide would
    /// fill the memory with them.
    fn tv_guide_drop_picture(&mut self, new: Option<Arc<str>>, cx: &mut Context<Self>) {
        let image = |url: &Arc<str>| self.images.get(&**url).cloned().flatten();
        let old = new.and_then(|new| older(&mut self.tv.guide.pictures, new));
        if let Some(old) = old.as_ref().and_then(image) {
            // Two programs can have the same picture.
            let mut kept = self.tv.guide.pictures.iter().filter_map(image);
            if !kept.any(|kept| kept.id() == old.id()) {
                old.release_asset(cx);
            }
        }
    }

    /// How wide the row of filters can be, with the rings of the first and the last one.
    fn tv_guide_room(&self, layout: &Layout) -> f32 {
        let beside = if layout.is_small { 0. } else { RIGHT + PICTURE + RING };
        self.tv.screen.0 - LEFT - beside
    }

    /// How much of its usual space the row of filters has. In some languages it would be too long.
    pub(super) fn tv_guide_squeeze(&self, window: &Window) -> f32 {
        if !matches!(self.page, Page::Guide(_)) {
            return 1.;
        }
        let rem = window.rem_size();
        let names: f32 = self.tv_live_chips().into_iter().fold(0., |sum, chip| {
            let (icon, name, is_on) = self.tv_live_chip(chip);
            if icon.is_some() {
                return sum + 60.;
            }
            let look = self
                .styles
                .look(StyleRefinement::default(), if is_on { OPEN_TAB } else { TAB });
            let mut style = window.text_style();
            style.refine(&look.text);
            style.font_weight = FontWeight::NORMAL;
            let line = text_line(&name.into(), &style, u(26.).to_pixels(rem), None, window);
            sum + line.width() / u(1.).to_pixels(rem)
        });
        let room = self.tv_guide_room(&Layout::new(self.tv.screen.1)) - 2. * RING;
        squeeze(names, self.tv_live_chips().len(), room)
    }

    fn tv_guide_chips(&self, layout: &Layout, cx: &mut Context<Self>) -> Div {
        let chips = self.tv_live_chips();
        let faces: Vec<_> = chips.iter().map(|chip| self.tv_live_chip(*chip)).collect();
        let faces: Vec<_> = faces.iter().map(|(_, name, is_on)| (name, is_on)).collect();
        let key = key((faces, self.tv.place.chip, self.tv_selects(Spot::Chips)));
        let width = self.tv_guide_room(layout);
        let chips = self.tv_part(("chips", 0), key, (width, 60. + 2. * RING), cx, || {
            |app, window, cx| app.tv_draw_chips(window, cx)
        });
        div()
            .absolute()
            .left(u(LEFT - RING))
            .top(u(layout.chips - RING))
            .child(chips)
    }

    /// The times above the programs, one for every half hour.
    fn tv_guide_times(&self, start: i64, long: i64) -> AnyElement {
        let zone = TimeZone::system();
        let clock = clock_format();
        let room = if has_24_hours() { 480 } else { 780 };
        let times = (0..).map(|n| n * HALF_HOUR).take_while(|time| time + room < long);
        let times = times.map(|time| {
            let left = time as f32 / 60. * MINUTE;
            let time = Timestamp::from_second(start + time).unwrap_or_default();
            let time = time.to_zoned(zone.clone()).strftime(clock).to_string();
            div().absolute().left(u(left)).child(time)
        });
        let line = div().size_full().text_size(u(26.)).line_height(u(36.));
        let paint = &self.tv.paint;
        let mut line = self.styles.look(line.text_color(paint.dim(0.72)), GRID);
        on_page(line.text_style(), paint);
        line.text_style().color.get_or_insert(paint.dim(0.72));
        line.bg(transparent_black()).children(times).into_any_element()
    }

    fn tv_guide_painted(&self, channel: Option<&Item>, is_here: bool, now: i64, start: i64, long: i64) -> Painted {
        let until = start + long;
        let selected = is_here.then(|| self.tv_guide_cell(channel, now)).flatten();
        let empty = Listing::default();
        let listing = channel.and_then(|channel| self.tv.guide.listings.get(&channel.id));
        let listing = listing.unwrap_or(&empty);
        let mut boxes: Vec<PaintedBox> = Vec::new();
        let mut add = |cell: Cell| {
            let show = cell.program.map(|n| &listing.programs[n].show);
            let look = match (show, cell.is_known) {
                (Some(_), _) if cell.end <= now => Look::Over,
                (Some(_), _) if cell.has(now) => Look::Running,
                (Some(_), _) => Look::Later,
                (None, true) => Look::Empty,
                (None, false) => Look::Waiting,
            };
            let is_selected = selected.is_some_and(|selected| selected.start == cell.start);
            let end = cell.end.min(until) - start;
            if look == Look::Waiting
                && let Some(last) = boxes.last_mut().filter(|last| last.look == Look::Waiting)
            {
                last.until = end;
                last.is_selected |= is_selected;
                return;
            }
            boxes.push(PaintedBox {
                from: cell.start.max(start) - start,
                until: end,
                name: match (show, look) {
                    (Some(show), _) => show.name.clone(),
                    (None, Look::Empty) => t!("No listings").into(),
                    (None, _) if self.tv.guide.has_failed => t(NOT_LOADED).into(),
                    _ => SharedString::default(),
                },
                look,
                is_selected,
                has_timer: show.is_some_and(|show| !show.timer.is_empty()),
            });
        };
        self.tv_guide_cells(listing, start, until).for_each(&mut add);
        Painted {
            number: channel
                .and_then(|channel| channel.channel_number.clone())
                .unwrap_or_default()
                .into(),
            name: channel.map(|channel| channel.name.clone()).unwrap_or_default().into(),
            boxes,
        }
    }

    /// A click on the name of a channel or on a box.
    fn tv_press_guide(&mut self, channel: usize, x: f32, window: &mut Window, cx: &mut Context<Self>) {
        let (now, long) = (now(), self.tv_guide_long());
        self.tv.place.spot = Spot::Cards;
        self.tv.place.at = channel;
        if x < TIME {
            if let Some(channel) = self.tv_item(channel).cloned() {
                self.tv_watch(channel, window, cx);
            }
            return;
        }
        let here = &mut self.tv.place.guide;
        let time = here.start(now) + ((x - TIME) / MINUTE * 60.) as i64;
        here.at = Some(time.min(here.start(now) + long - 1));
        self.tv_guide_enter(window, cx);
    }
}

impl Show {
    /// What the server does with it, until it is over. Right after "Record" it still says that it will.
    pub(crate) fn state(&self, now: i64) -> Option<&'static str> {
        if self.timer.is_empty() || self.end <= now {
            None
        } else if self.is_recording || self.start <= now {
            Some(t!("Recording now"))
        } else {
            Some(t!("Will be recorded"))
        }
    }

    /// "S1 E4, Chapter 3"
    pub(crate) fn episode(&self) -> Option<String> {
        let title = Some(self.episode.clone()).filter(|title| !title.is_empty());
        let parts: Vec<_> = [card::episode_number(&self.item), title]
            .into_iter()
            .flatten()
            .collect();
        (!parts.is_empty()).then(|| parts.join(", "))
    }
}

impl Painted {
    fn paint(
        &self,
        row: Bounds<Pixels>,
        names: f32,
        finish: &[Style; 3],
        paint: &Paint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (base, rem) = (window.text_style(), window.rem_size());
        let p = |pixels: f32| u(pixels).to_pixels(rem);
        let high = p(BOX);
        let line = |text: &SharedString,
                    style: &TextStyle,
                    size: f32,
                    width: f32,
                    left: f32,
                    window: &mut Window,
                    cx: &mut App| {
            let line = text_line(text, style, p(size), Some(p(width)), window);
            let _ = line.paint(
                point(row.left() + p(left), row.top()),
                high,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        };
        let mut style = base.clone();
        style.refine(&finish[2].text);
        let name = TextStyle {
            color: paint.ink,
            ..style.clone()
        };
        let number = TextStyle {
            color: paint.dim(0.5),
            ..style
        };
        line(&self.number, &number, 28., names, 0., window, cx);
        line(&self.name, &name, 28., TIME - LEFT - names - 16., names, window, cx);
        for shown in &self.boxes {
            let left = TIME - LEFT + shown.from as f32 / 60. * MINUTE;
            let width = ((shown.until - shown.from) as f32 / 60. * MINUTE - SPACE).max(4.);
            let place = Bounds::new(point(row.left() + p(left), row.top()), size(p(width), high));
            let is_running = shown.look == Look::Running;
            let mut look = finish[usize::from(is_running)].clone();
            let strength = match shown.look {
                Look::Running | Look::Later => 1.,
                Look::Over => 0.55,
                Look::Empty | Look::Waiting => 0.5,
            };
            if shown.is_selected {
                look.background = Some(paint.fill.into());
                look.border_widths = Default::default();
            } else if strength < 1. {
                look.background = Some(paint.dim(0.05).into());
                on_page(&mut look.text, paint);
            }
            let mut text = base.clone();
            text.color = paint.ink;
            text.refine(&look.text);
            text.color = if shown.is_selected {
                paint.on_fill
            } else {
                text.color.opacity(strength)
            };
            text.font_weight = if shown.is_selected {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            };
            look.paint(place, window, cx, |window, cx| {
                /// The red dot, and the space before it.
                const DOT: f32 = 18.;
                let pad = if width < 5. * PAD { SMALL_PAD } else { PAD };
                let dot = if shown.has_timer { DOT + SMALL_PAD } else { 0. };
                let room = width - 2. * pad - dot;
                // Less than two letters say nothing.
                if room > 48. {
                    line(&shown.name, &text, 27., room, left + pad, window, cx);
                }
                if shown.has_timer && width > DOT + 8. {
                    let side = (width - DOT - pad).max((width - DOT) / 2.);
                    let at = point(place.left() + p(side), place.center().y - p(DOT / 2.));
                    let dot = Bounds::new(at, size(p(DOT), p(DOT)));
                    window.paint_quad(fill(dot, rgb(card::RECORDING)).corner_radii(p(DOT / 2.)));
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AGAIN, Arc, BOX, Cell, EMPTY, HALF_HOUR, HOUR, HashMap, Here, Instant, LAST, Layout, Listing, PART, Rows, STEP,
        Show, comes_first, day_after, first_row, floor, next_day, older, slots, trim, wanted,
    };
    use crate::Item;
    use serde_json::json;

    /// Programs by their names, starts and ends in minutes.
    fn shows(programs: &[(&str, i64, i64)]) -> Vec<Arc<Show>> {
        let time = |minutes: i64| jiff::Timestamp::from_second(minutes * 60).unwrap().to_string();
        let item = |(name, start, end): &(&str, i64, i64)| -> Item {
            let item = json!({"Id": name, "Name": name, "StartDate": time(*start), "EndDate": time(*end)});
            serde_json::from_value(item).unwrap()
        };
        let shows = programs.iter().map(|program| Show::new(item(program)));
        shows.flatten().map(Arc::new).collect()
    }

    fn listing(programs: &[(&str, i64, i64)]) -> Listing {
        let mut listing = Listing::default();
        listing.put(0, PART, shows(programs));
        listing.parts.insert(0, Some(Instant::now()));
        listing
    }

    fn names(listing: &Listing) -> Vec<(&str, i64, i64)> {
        let programs = listing.programs.iter();
        let program = programs.map(|entry| (entry.show.item.id.as_str(), entry.start / 60, entry.end / 60));
        program.collect()
    }

    fn cell(start: i64, end: i64, program: Option<usize>) -> Cell {
        Cell {
            start: start * 60,
            end: end * 60,
            program,
            is_known: true,
        }
    }

    #[test]
    fn a_long_row_of_filters_gets_closer_together() {
        let long = |names: f32, part: f32| {
            let [pad, gap, apart] = super::CHIP.map(|space| space * part);
            names + 8. * (2. * pad + gap) + apart
        };
        // English has the usual space.
        assert_eq!(super::squeeze(840., 9, 1500.), 1.);
        for names in [920., 950., 1000., 1100.] {
            let part = super::squeeze(names, 9, 1500.);
            assert!(part < 1. && part > 0.6 && long(names, 1.) > 1500., "{names}");
            assert!((1470.0..1475.).contains(&long(names, part)), "{names}");
        }
        assert_eq!(super::squeeze(1900., 9, 1500.), 0.4);
    }

    #[test]
    fn a_program_has_its_times_and_its_recording() {
        let show = |json| Show::new(serde_json::from_value(json).unwrap());
        let times = json!({"StartDate": "1970-01-01T01:00:00.0000000Z", "EndDate": "1970-01-01T02:00:00.0000000Z", "TimerId": "t", "Status": "InProgress", "IsSeries": true});
        let news = show(times).unwrap();
        assert_eq!((news.start, news.end), (HOUR, 2 * HOUR));
        assert_eq!((news.timer.as_str(), news.is_series), ("t", true));
        assert_eq!(news.state(0), Some("Recording now"));
        let times = json!({"StartDate": "1970-01-01T01:00:00Z", "EndDate": "1970-01-01T02:00:00Z", "TimerId": "t", "Status": "New"});
        let state = |time| show(times.clone()).unwrap().state(time);
        assert_eq!(
            (state(0), state(HOUR)),
            (Some("Will be recorded"), Some("Recording now"))
        );
        // The words go together with the button that cancels it.
        assert_eq!(news.state(2 * HOUR - 1), Some("Recording now"));
        assert!(news.state(2 * HOUR).is_none() && news.orders(2 * HOUR).is_empty());
        // The answer of 10.11.11 for a series that is recorded, when this one was canceled alone.
        let left_out = json!({"StartDate": "1970-01-01T01:00:00Z", "EndDate": "1970-01-01T02:00:00Z", "IsSeries": true, "SeriesTimerId": "s"});
        let left_out = show(left_out).unwrap();
        assert!(left_out.is_planned && left_out.timer.is_empty() && !news.is_planned);
        assert!(show(json!({"StartDate": "1970-01-01T01:00:00Z"})).is_none());
        assert!(show(json!({"StartDate": "1970-01-01T01:00:00Z", "EndDate": "1970-01-01T01:00:00Z"})).is_none());
    }

    #[test]
    fn a_part_replaces_what_was_there_at_its_time() {
        let mut listing = listing(&[("a", 0, 60), ("b", 60, 120), ("long", 300, 420)]);
        // The next part has the program that runs into it too.
        listing.put(PART, 2 * PART, shows(&[("long", 300, 420), ("c", 420, 480)]));
        let expected = [("a", 0, 60), ("b", 60, 120), ("long", 300, 420), ("c", 420, 480)];
        assert_eq!(names(&listing), expected);
        listing.put(0, PART, shows(&[("new", 0, 90), ("long", 300, 420)]));
        assert_eq!(names(&listing), [("new", 0, 90), ("long", 300, 420), ("c", 420, 480)]);
        // A guide can have programs that overlap or that are there twice.
        listing.put(0, PART, shows(&[("x", 0, 90), ("y", 60, 120), ("z", 60, 120)]));
        assert_eq!(names(&listing), [("x", 0, 60), ("z", 60, 120), ("c", 420, 480)]);
    }

    #[test]
    fn every_time_has_one_box() {
        let listing = listing(&[("a", 10, 60), ("b", 60, 65), ("c", 150, 355)]);
        assert_eq!(listing.cell(10 * 60), cell(10, 60, Some(0)));
        assert_eq!(listing.cell(60 * 60), cell(60, 65, Some(1)));
        assert_eq!(listing.cell(0), cell(0, 10, None));
        // A long time without a program has several boxes.
        assert_eq!(listing.cell(70 * 60), cell(65, 120, None));
        assert_eq!(listing.cell(130 * 60), cell(120, 150, None));
        assert_eq!(Listing::default().cell(100).end, HALF_HOUR);
        let unknown = listing.cell(PART + 100);
        assert!(!unknown.is_known && unknown.start == PART && unknown.end == PART + HALF_HOUR);

        // They follow each other without a hole, to the right and to the left.
        let (mut at, mut starts) = (0, vec![]);
        while at < 2 * PART {
            let cell = listing.cell(at);
            assert!(cell.start == at && cell.end > at && cell.end - cell.start <= EMPTY.max(205 * 60));
            starts.push(at);
            at = listing.next(cell, true, false).unwrap().start;
        }
        while let Some(start) = starts.pop() {
            assert_eq!(listing.next(listing.cell(at), false, false).unwrap().start, start);
            at = start;
        }
    }

    #[test]
    fn with_a_kind_only_programs_can_be_selected() {
        let listing = listing(&[("a", 10, 60), ("b", 200, 230), ("c", 300, 330)]);
        let near = |time: i64| listing.near(time * 60, 0, 240 * 60).map(|cell| cell.program.unwrap());
        assert_eq!((near(20), near(90), near(239)), (Some(0), Some(1), Some(1)));
        assert_eq!(listing.near(0, 70 * 60, 100 * 60), None);
        let next = |n: usize, is_right| listing.next(listing.program(n).unwrap(), is_right, true);
        assert_eq!(next(0, true), listing.program(1));
        assert_eq!((next(0, false), next(2, true)), (None, None));
    }

    #[test]
    fn the_time_on_the_screen_moves_only_as_far_as_it_has_to() {
        const LONG: i64 = 160 * 60;
        let now = 100 * HALF_HOUR + 600;
        let at = |half_hours: i64| (100 + half_hours) * HALF_HOUR;
        let select = |here: &mut Here, start: i64, end: i64| {
            let cell = Cell {
                start,
                end,
                program: Some(0),
                is_known: true,
            };
            here.select(cell, now, LONG);
            (here.start(now) - at(0)) / HALF_HOUR
        };
        let mut here = Here::default();
        assert_eq!((here.start(now), here.time(now, LONG)), (at(0), now));
        assert_eq!(select(&mut here, at(2), at(4)), 0);
        assert_eq!(here.time(now, LONG), at(2));
        // An hour of a long program is enough.
        assert_eq!(select(&mut here, at(4), at(16)), 1);
        assert_eq!(select(&mut here, at(16), at(17)), 12);
        // To the left it is the end of the long one that comes first.
        assert_eq!(select(&mut here, at(4), at(16)), 12);
        assert_eq!(select(&mut here, at(2), at(4)), 2);
        // Back at the present, the guide goes on with the time.
        assert_eq!(select(&mut here, at(-3), at(2)), 0);
        assert_eq!(here, Here::default());
        let later = now + 5 * HALF_HOUR;
        assert_eq!((here.start(later), here.time(later, LONG)), (at(5), later));
    }

    #[test]
    fn a_guide_that_was_left_does_not_stay_behind_the_present() {
        const LONG: i64 = 160 * 60;
        let now = 100 * HALF_HOUR + 600;
        let mut here = Here::default();
        let film = Cell {
            start: 104 * HALF_HOUR,
            end: 106 * HALF_HOUR,
            program: Some(0),
            is_known: true,
        };
        here.select(film, now, LONG);
        here.select(film, now, 60 * 60);
        assert_eq!(here.start(now), 104 * HALF_HOUR);
        // Four hours later, and on the next day.
        for later in [now + 4 * HOUR, now + 24 * HOUR] {
            assert_eq!(here.start(later), floor(later));
            assert_eq!(here.time(later, LONG), floor(later));
            // The next box is one that is on or comes later.
            let next = Listing::default().next(Listing::default().cell(here.time(later, LONG)), true, false);
            assert!(next.unwrap().end > here.first(later));
        }
        // The past that the user has chosen stays.
        here.go(90 * HALF_HOUR, now);
        assert_eq!(here.start(now + 24 * HOUR), 90 * HALF_HOUR);
    }

    #[test]
    fn a_kind_of_programs_has_no_end_after_a_day() {
        const LONG: i64 = 160 * 60;
        const DAY: i64 = 24 * HOUR;
        let nine = 1000 * HALF_HOUR;
        let whole = nine..nine + DAY;
        let here = Here::default();
        let next =
            |here: &Here, whole, now: i64, is_right, is_last| next_day(here, whole, now, LONG, is_right, is_last);
        // Without a key, also after a night.
        let after = |hours: i64| day_after(&here, &whole, nine + hours * HOUR + 600, LONG);
        assert_eq!((after(0), after(21)), (None, None));
        assert_eq!((after(22), after(30)), (Some(nine + 22 * HOUR), Some(nine + 30 * HOUR)));
        // A key asks earlier.
        assert_eq!(next(&here, &whole, nine + 18 * HOUR, true, false), None);
        assert_eq!(
            next(&here, &whole, nine + 19 * HOUR, true, false),
            Some(nine + 19 * HOUR)
        );

        // The last program of the day on a channel is at 14:00, and the next one at 10:00 of the day after.
        let mut here = Here::default();
        let game = |start: i64| Cell {
            start,
            end: start + HOUR,
            program: Some(0),
            is_known: true,
        };
        here.select(game(nine + 5 * HOUR), nine, LONG);
        let start = here.start(nine);
        assert!(start > nine && start + DAY > nine + 25 * HOUR);
        assert_eq!(next(&here, &whole, nine, true, false), None);
        assert_eq!(next(&here, &whole, nine, true, true), Some(start));
        // That day has nothing either, and the same day does not come twice.
        let other = start..start + DAY;
        assert_eq!(next(&here, &other, nine, true, true), None);

        // The way back has its own programs again, and ends at the present.
        assert_eq!(next(&here, &other, nine, false, false), Some(nine));
        assert_eq!(next(&here, &whole, nine, false, true), None);
        // The match of the next day is on the screen, and the one before it is not in this day any more.
        let mut here = Here::default();
        here.select(game(nine + 25 * HOUR), nine, LONG);
        let (start, later) = (here.start(nine), nine + 18 * HOUR..nine + 42 * HOUR);
        let day = next(&here, &later, nine, false, true).unwrap();
        assert!(day < nine + 5 * HOUR && day + DAY >= start + LONG);
        assert_eq!(next(&here, &later, nine, false, false), None);
        let earlier = day..day + DAY;
        assert_eq!(next(&here, &earlier, nine, false, true), None);
        assert_eq!(day_after(&here, &earlier, nine, LONG), None);
        // The guide of the server ends after two weeks.
        here.go(nine + LAST - HOUR, nine);
        let end = nine + LAST - DAY..nine + LAST;
        assert_eq!(next(&here, &end, nine, true, true), None);
    }

    #[test]
    fn only_the_last_pictures_stay() {
        let url = |n: usize| Arc::from(n.to_string());
        let mut pictures = Vec::new();
        assert!((0..8).all(|n| older(&mut pictures, url(n)).is_none()));
        assert_eq!(older(&mut pictures, url(7)), None);
        // Back at the first one, so the second one is the oldest.
        assert_eq!(older(&mut pictures, url(0)), None);
        assert_eq!(older(&mut pictures, url(8)), Some(url(1)));
        assert_eq!((pictures.len(), pictures.contains(&url(0))), (8, true));
    }

    #[test]
    fn the_past_is_there_after_the_user_has_gone_to_it() {
        let now = 100 * HALF_HOUR + 600;
        let mut here = Here::default();
        assert_eq!(here.first(now), 100 * HALF_HOUR);
        here.go(94 * HALF_HOUR, now);
        assert_eq!((here.start(now), here.first(now)), (94 * HALF_HOUR, 94 * HALF_HOUR));
        here.go(148 * HALF_HOUR, now);
        assert_eq!((here.start(now), here.first(now)), (148 * HALF_HOUR, 100 * HALF_HOUR));
        here.go(100 * HALF_HOUR, now);
        assert_eq!(here, Here::default());
        // A selected time that has left the screen is at its start.
        here.at = Some(101 * HALF_HOUR);
        assert_eq!(here.time(now + 2 * HOUR, HOUR), 104 * HALF_HOUR);
        assert!(LAST > 14 * 86400 && !AGAIN.is_zero());
    }

    #[test]
    fn the_programs_on_the_screen_are_asked_for_first() {
        let ids = |names: &str| names.split(' ').map(str::to_owned).collect::<Vec<_>>();
        let (shown, around) = (ids("c d"), ids("e f a b"));
        let mut listings: HashMap<String, Listing> = HashMap::new();
        let give = |listings: &mut HashMap<String, Listing>, wanted: Option<(Vec<String>, i64)>| {
            let (ids, part) = wanted.unwrap();
            for id in &ids {
                let listing = listings.entry(id.clone()).or_default();
                assert!(listing.parts.insert(part, Some(Instant::now())).is_none());
            }
            (ids.concat(), part)
        };
        let ask = |listings: &HashMap<String, Listing>| wanted(listings, &shown, &around, 4..6);
        let next = ask(&listings);
        assert_eq!(give(&mut listings, next), ("cdefab".into(), 4));
        let next = ask(&listings);
        assert_eq!(give(&mut listings, next), ("cdefab".into(), 5));
        let next = ask(&listings);
        assert_eq!(give(&mut listings, next), ("cdefab".into(), 6));
        assert_eq!(ask(&listings), None);
        // After a recording only the ones that have to come again do.
        listings.get_mut("d").unwrap().parts.insert(5, None);
        assert_eq!(ask(&listings), Some((ids("d"), 5)));

        // A request for the screen takes the place of one that is not, and no other one does.
        let first = |asked: (&str, i64), next: (&str, i64)| {
            comes_first(&(ids(asked.0), asked.1), &(ids(next.0), next.1), &shown, &(4..6))
        };
        assert!(first(("c x", 4), ("d", 5)) && first(("a b", 4), ("a b", 4)) && first(("c d", 6), ("a", 4)));
        assert!(!first(("a b", 4), ("d", 4)) && !first(("c d", 6), ("c", 5)));

        trim(&mut listings, &ids("c d e"), 9..10);
        assert_eq!(listings.len(), 3);
        assert!(listings.values().all(|listing| listing.parts.is_empty()));
    }

    #[test]
    fn the_selected_channel_stays_on_the_screen() {
        assert_eq!((first_row(0, 5, 6, 500), first_row(0, 6, 6, 500)), (0, 1));
        assert_eq!((first_row(10, 9, 6, 500), first_row(10, 12, 6, 500)), (9, 10));
        // The list can be shorter now.
        assert_eq!((first_row(490, 5, 6, 7), first_row(3, 0, 6, 0)), (1, 0));

        // The first channels of a very long list are not here any more.
        let channels = ["a", "b", "c"].map(|id| serde_json::from_value::<Item>(json!({"Id": id})).unwrap());
        let rows = Rows::some(&channels, 100, |channel| channel.id != "b");
        assert_eq!(
            (rows.len(), rows.channel(0), rows.channel(1)),
            (2, Some(100), Some(102))
        );

        let rows = Rows::Some(vec![2, 7, 9]);
        assert_eq!((rows.find(7), rows.find(3), rows.find(40)), (1, 1, 2));
        assert_eq!((rows.channel(2), rows.channel(3)), (Some(9), None));
        assert_eq!((Rows::All(3).find(9), Rows::All(0).find(9)), (2, 0));
    }

    #[test]
    fn the_logos_of_the_rows_are_the_ones_of_their_channels() {
        // With a kind of programs the rows are not at the places of the channels.
        let rows = Rows::Some(vec![2, 7, 9, 40]);
        assert_eq!((rows.channels(0..2), rows.channels(1..4)), (2..8, 7..41));
        assert_eq!(rows.channels(2..9), 9..41);
        assert_eq!(
            (Rows::All(500).channels(40..60), Rows::All(50).channels(40..60)),
            (40..60, 40..50)
        );
        assert_eq!(
            (Rows::All(0).channels(0..0), Rows::Some(Vec::new()).channels(0..3)),
            (0..0, 0..0)
        );
    }

    #[test]
    fn an_upright_row_builds_no_more_than_it_shows() {
        let ids: Vec<_> = (0..72).map(|n| n.to_string()).collect();
        let every_five = (0..).zip(&ids).map(|(n, id)| (id.as_str(), n * 5, n * 5 + 5));
        let every_five: Vec<_> = every_five.collect();
        let names = |programs: &[(&str, i64, i64)], is_short: bool| {
            let listing = listing(programs);
            let mut built = 0;
            let first = listing.cell(0);
            let cells = std::iter::successors(Some(first), |cell| (cell.end < PART).then(|| listing.cell(cell.end)));
            let slots = slots(&listing, cells.inspect(|_| built += 1), is_short);
            let names = slots
                .iter()
                .map(|slot| slot.show.as_ref().map(|show| show.item.id.clone()));
            (names.collect::<Vec<_>>(), built)
        };
        let name = |name: &str| Some(name.to_owned());
        assert_eq!(names(&every_five, true), (vec![name("0"), name("1")], 2));
        assert_eq!(names(&every_five, false).1, 72);
        // A gap is one box, and what comes after it is the next program.
        let gap = [("a", 0, 30), ("b", 330, 345), ("c", 345, 360)];
        assert_eq!(names(&gap, true).0, [name("a"), None, name("b")]);
        assert_eq!(names(&gap[1..], true).0, [None, name("b")]);
        assert_eq!(names(&gap, false).0, [name("a"), None, name("b"), name("c")]);
    }

    #[test]
    fn a_large_interface_has_room_for_channels_too() {
        let rows = |bottom| (Layout::new(bottom).rows, Layout::new(bottom).is_small);
        // The usual size of a TV, the one of the design, and larger ones.
        assert_eq!((rows(1271.), rows(1080.)), ((8, false), (6, false)));
        assert_eq!((rows(720.), rows(635.), rows(540.)), ((4, true), (3, true), (2, true)));
        for bottom in [540., 635., 799., 800., 1080., 1271.] {
            let layout = Layout::new(bottom);
            assert!(layout.top + layout.rows as f32 * STEP - (STEP - BOX) <= bottom);
        }
    }
}
