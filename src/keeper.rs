//! Keeps the downloads running on Android while another app is on the screen, and shows how far they are.
use crate::downloads;
use jfc_core::offline::{Progress, State, Title, WaitsFor};
use jfc_text::{plural, t};
use std::sync::Arc;

/// What the notification says while something loads or waits. None if there is nothing to do.
fn notice(titles: &[Arc<Title>], progress: Option<&Progress>, waits_for: WaitsFor) -> Option<(String, String, i32)> {
    let waiting = titles.iter().filter(|title| title.state == State::Waiting).count();
    if waiting == 0 || !matches!(waits_for, WaitsFor::Nothing | WaitsFor::Server | WaitsFor::Network) {
        return None;
    }
    let running = progress.and_then(|progress| {
        let title = titles.iter().find(|title| title.item.id == progress.id)?;
        Some((title, progress))
    });
    let Some((title, progress)) = running else {
        let title = plural!(
            "%{count} download is waiting",
            "%{count} downloads are waiting",
            count = waiting
        );
        return Some((title, t(downloads::waiting(waits_for)).to_owned(), -1));
    };
    let percent = progress.percent();
    let name = match percent {
        Some(percent) => format!("{}, {}", title.item.name, downloads::percent_of(percent as f32)),
        None => title.item.name.clone(),
    };
    let more = waiting - 1;
    let more = (more > 0).then(|| plural!("%{count} more is waiting", "%{count} more are waiting", count = more));
    let left = progress.seconds_left().map(downloads::left);
    let left: Vec<_> = left.into_iter().chain(more).collect();
    let mut text = downloads::sentence(&left.join(", "));
    let short = downloads::short_name(&title.item);
    if short != title.item.name && !text.is_empty() {
        text = format!("{short}. {text}");
    } else if short != title.item.name {
        text = short;
    }
    Some((name, text, percent.map_or(-1, |percent| percent as i32)))
}

/// Whether the queue may use the network. `is_free` is None without one. That counts as waiting for Wi-Fi only where the
/// downloads wait for it. Elsewhere they wait for the server.
fn may_use(is_free: Option<bool>, only_free: bool) -> bool {
    !only_free || is_free == Some(true)
}

/// What it says when everything is here.
fn ready(titles: &[Arc<Title>], new: &[String]) -> Option<(String, String)> {
    let here = titles
        .iter()
        .filter(|title| title.state == State::Done && new.contains(&title.item.id));
    let names: Vec<_> = here.map(|title| downloads::short_name(&title.item)).collect();
    let title = match names.len() {
        0 => return None,
        count => plural!(
            "%{count} download is ready",
            "%{count} downloads are ready",
            count = count
        ),
    };
    Some((title, names.join(", ")))
}

#[cfg(target_os = "android")]
pub(super) use running::{MAY_COST, keep_running};

#[cfg(target_os = "android")]
mod running {
    use super::{may_use, notice, ready};
    use crate::mobile;
    use jfc_core::{
        offline::{Offline, State, Watch},
        store::Store,
    };
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    const PACE: Duration = Duration::from_secs(1);

    /// The user lets this list use a network that costs money. That ends with the list.
    pub(crate) static MAY_COST: AtomicBool = AtomicBool::new(false);

    /// Looks at the downloads until they are closed. The pages do nothing while another app is on the screen.
    pub(crate) fn keep_running(store: &Offline, settings: Store) {
        let watch = store.watch();
        std::thread::spawn(move || {
            follow(&watch, &settings);
            mobile::end_downloads("", "");
        });
    }

    fn follow(watch: &Watch, settings: &Store) {
        let (mut wanted, mut last_network, mut shown) = (Vec::new(), None, None);
        while let Some(store) = watch.store() {
            if mobile::IS_STOPPED.swap(false, Ordering::AcqRel) {
                store.stop_all(true);
                settings.update(|s| s.playback.downloads_stopped = true);
            }
            let only_free =
                settings.get().playback.download_on_wifi_only && !mobile::is_tv() && !MAY_COST.load(Ordering::Relaxed);
            let network = mobile::has_free_network();
            // Every change of the network wakes the queue.
            if last_network.replace((network, only_free)) != Some((network, only_free)) {
                store.allow_network(may_use(network, only_free));
            }
            let titles = store.titles();
            let next = notice(&titles, store.progress().as_ref(), store.waits_for());
            for title in titles.iter().filter(|title| title.state == State::Waiting) {
                if next.is_some() && !wanted.contains(&title.item.id) {
                    wanted.push(title.item.id.clone());
                }
            }
            match &next {
                // The job has to start again when Android has ended it, so this repeats what is shown.
                Some((title, text, percent)) => mobile::show_downloads(title, text, *percent, only_free),
                None if shown.is_some() => {
                    let is_over = !titles.iter().any(|title| title.state == State::Waiting);
                    let news = ready(&titles, &wanted).filter(|_| is_over).unwrap_or_default();
                    mobile::end_downloads(&news.0, &news.1);
                    if is_over {
                        wanted.clear();
                        MAY_COST.store(false, Ordering::Relaxed);
                    }
                }
                None => {}
            }
            shown = next;
            drop((titles, store));
            std::thread::sleep(PACE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, Progress, Title, WaitsFor, may_use, notice, ready};
    use serde_json::json;

    fn title(id: &str, name: &str, state: &str) -> Arc<Title> {
        let item = json!({"Id": id, "Name": name, "Type": "Episode", "SeriesName": "Harbor Street",
            "ParentIndexNumber": 2, "IndexNumber": 4});
        Arc::new(serde_json::from_value(json!({"item": item, "state": state})).unwrap())
    }

    #[test]
    fn only_a_phone_that_wants_wifi_waits_for_it() {
        let networks = [None, Some(false), Some(true)];
        assert_eq!(networks.map(|network| may_use(network, true)), [false, false, true]);
        // A TV with a cable, or a phone that may use mobile data.
        assert_eq!(networks.map(|network| may_use(network, false)), [true; 3]);
    }

    #[test]
    fn the_notification_says_what_loads_and_what_waits() {
        let titles = [
            title("a", "The Second Key", "Waiting"),
            title("b", "Fog Bell", "Waiting"),
        ];
        let progress = Progress {
            id: "a".into(),
            loaded: 43,
            total: Some(100),
            bytes_per_second: 0,
        };
        let text = |(title, text, percent): (&str, &str, i32)| Some((title.to_owned(), text.to_owned(), percent));
        let said = notice(&titles, Some(&progress), WaitsFor::Nothing);
        assert_eq!(
            said,
            text(("The Second Key, 43 %", "Harbor Street, S2 E4. 1 more is waiting", 43))
        );
        let said = notice(&titles, None, WaitsFor::Network);
        assert_eq!(said, text(("2 downloads are waiting", "Waiting for Wi-Fi", -1)));
        // The user has stopped it, or there is nothing left.
        assert_eq!(notice(&titles, None, WaitsFor::User), None);
        let done = [title("a", "The Second Key", "Done"), title("b", "Fog Bell", "Failed")];
        assert_eq!(notice(&done, None, WaitsFor::Nothing), None);
        let new = ["a".to_owned(), "b".to_owned()];
        let expected = Some(("1 download is ready".to_owned(), "Harbor Street, S2 E4".to_owned()));
        assert_eq!(ready(&done, &new), expected);
    }
}
