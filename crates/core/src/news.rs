//! What is new in a show. The server only sorts the shows by it.

use crate::api::Item;
use serde::{Deserialize, Serialize};

/// What came to the server in this time before the newest episode of a show is new too.
const TOGETHER: jiff::SignedDuration = jiff::SignedDuration::from_hours(24);

/// The episodes of a show that came last.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum New {
    Episode(Box<Item>),
    /// The first and the last one of several in a row.
    Episodes(Box<[Item; 2]>),
    /// All episodes of a season. This is one of them.
    Season(Box<Item>),
    Count(usize),
}

/// What the app says about a show.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Words {
    pub new: Option<New>,
    /// The episode that the user is in, or the one that comes next.
    pub next: Option<Item>,
}

/// The newest episodes of a library or all episodes of a show, the newest one first.
pub struct Newest {
    pub episodes: Vec<Item>,
    /// Older ones are not missing.
    pub is_all: bool,
}

fn came(episode: &Item) -> Option<jiff::Timestamp> {
    episode.date_created.as_deref()?.parse().ok()
}

impl Newest {
    /// What came last for a show. `None` if that needs older episodes than these.
    pub fn of(&self, show: &str) -> Option<New> {
        let is_its = |episode: &&Item| episode.series_id.as_deref() == Some(show);
        let its: Vec<&Item> = self.episodes.iter().filter(is_its).collect();
        let start = came(its.first()?)? - TOGETHER;
        let is_older = |episode: &Item| came(episode).is_some_and(|at| at < start);
        if !self.is_all && !self.episodes.last().is_some_and(is_older) {
            return None;
        }
        let (before, mut new): (Vec<_>, Vec<_>) = its.into_iter().partition(|episode| is_older(episode));
        let place = |episode: &Item| (episode.parent_index_number, episode.index_number);
        new.sort_by_key(|episode| place(episode));
        // The same episode in two files.
        new.dedup_by(|next, episode| next.index_number.is_some() && place(next) == place(episode));
        let [first, .., last] = new[..] else {
            return new.first().map(|episode| New::Episode(Box::new((*episode).clone())));
        };
        let season = first.parent_index_number;
        let is_in = |episode: &&Item| episode.parent_index_number == season;
        if season.is_some() && first.index_number.is_some() && new.iter().all(is_in) {
            if first.index_number <= Some(1) {
                if !self.is_all {
                    // The others of this season can have come long ago.
                    return None;
                }
                if !before.iter().any(is_in) {
                    return Some(New::Season(Box::new(first.clone())));
                }
            }
            let end = |episode: &Item| episode.index_number_end.or(episode.index_number);
            let follows = |pair: &[&Item]| pair[1].index_number == end(pair[0]).map(|end| end + 1);
            if new.windows(2).all(follows) {
                return Some(New::Episodes(Box::new([first.clone(), last.clone()])));
            }
        }
        Some(New::Count(new.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::{Item, New, Newest};
    use serde_json::json;

    /// An episode of the show "a", by its season, its number and the hours since it came.
    fn episode((season, number, hours): (i32, i32, i64)) -> Item {
        let came = jiff::Timestamp::UNIX_EPOCH + jiff::SignedDuration::from_hours(100_000 - hours);
        let episode = json!({"Id": format!("{season}x{number}"), "Type": "Episode", "SeriesId": "a",
            "ParentIndexNumber": season, "IndexNumber": number, "DateCreated": came.to_string()});
        serde_json::from_value(episode).unwrap()
    }

    fn new(episodes: &[(i32, i32, i64)], is_all: bool) -> String {
        let mut episodes: Vec<_> = episodes.iter().copied().map(episode).collect();
        episodes.sort_by(|a, b| b.date_created.cmp(&a.date_created));
        match (Newest { episodes, is_all }.of("a")) {
            None => "-".into(),
            Some(New::Episode(episode)) => episode.id.clone(),
            Some(New::Episodes(ends)) => format!("{} to {}", ends[0].id, ends[1].id),
            Some(New::Season(episode)) => format!("season {}", episode.parent_index_number.unwrap()),
            Some(New::Count(count)) => count.to_string(),
        }
    }

    #[test]
    fn what_came_with_the_newest_episode_is_new() {
        for is_all in [true, false] {
            assert_eq!(new(&[(1, 10, 170), (1, 11, 2)], is_all), "1x11");
            // A day before is still together, and more is not.
            assert_eq!(
                new(&[(1, 8, 27), (1, 9, 26), (1, 10, 5), (1, 11, 2)], is_all),
                "1x9 to 1x11"
            );
            // One is missing between them, or they belong to two seasons.
            assert_eq!(new(&[(1, 1, 99), (1, 3, 2), (1, 5, 2)], is_all), "2");
            assert_eq!(new(&[(1, 1, 99), (1, 8, 2), (2, 1, 2), (2, 2, 2)], is_all), "3");
            // The same one twice.
            assert_eq!(new(&[(1, 1, 99), (1, 4, 2), (1, 4, 3)], is_all), "1x4");
        }
        assert_eq!(new(&[], true), "-");
    }

    #[test]
    fn only_all_episodes_say_that_a_season_is_whole() {
        let second = [(1, 1, 900), (1, 2, 900), (2, 1, 3), (2, 2, 2), (2, 3, 1)];
        assert_eq!(
            (new(&second, true), new(&second, false)),
            ("season 2".into(), "-".into())
        );
        // The end of it was here already.
        let start = [(2, 1, 3), (2, 2, 2), (2, 3, 900)];
        assert_eq!(new(&start, true), "2x1 to 2x2");
        // Without an older one after them there can be more of these.
        let end = [(1, 9, 3), (1, 10, 2), (1, 11, 1)];
        assert_eq!((new(&end, true), new(&end, false)), ("1x9 to 1x11".into(), "-".into()));
    }

    #[test]
    fn two_episodes_in_one_file_are_in_the_row() {
        let mut episodes = [(1, 6, 1), (1, 4, 2), (1, 3, 90)].map(episode);
        episodes[1].index_number_end = Some(5);
        let newest = Newest {
            episodes: episodes.into(),
            is_all: true,
        };
        assert!(matches!(newest.of("a"), Some(New::Episodes(_))));
        assert!(newest.of("b").is_none());
    }
}
