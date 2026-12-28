use std::collections::HashMap;
use std::io::{self, Read};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::{MutexGuard, PoisonError};
use std::time::SystemTime;

use super::*;

/// How long a speed counts.
const LASTS: Duration = Duration::from_secs(3600);
/// After this time a slow connection can be a fast one again, and a test that has not helped can be repeated.
const AGAIN: Duration = Duration::from_secs(120);
/// So much has to come before it shows a speed, from one picture or from several small ones. Less is here at once when
/// the app was busy for a moment.
const SAMPLE: u64 = 96 << 10;
/// Jellyfin rounds this up to 2 MiB. It would send 4 MiB for 3000000.
const TEST_SIZE: &str = "2000000";
const LEAST_TEST: u64 = 16 << 10;

/// What a connection carries, in bits per second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Speed {
    #[default]
    Unknown,
    /// The server or the size of the answer was the limit.
    AtLeast(u64),
    About(u64),
}

impl Speed {
    pub(super) fn bits(self) -> u64 {
        match self {
            Self::Unknown => 0,
            Self::AtLeast(bits) | Self::About(bits) => bits,
        }
    }

    fn with(self, new: Self) -> Self {
        match (self, new) {
            (Self::AtLeast(old), Self::AtLeast(new)) => Self::AtLeast(old.max(new)),
            // Twice as much is another connection. Less than that can be an error of the measurement.
            (Self::About(old), Self::AtLeast(new)) if new < 2 * old => Self::About(old.max(new)),
            (old, Self::Unknown) => old,
            _ => new,
        }
    }
}

#[derive(Default)]
struct Known {
    speed: Speed,
    /// `Instant` can stand still while the device sleeps.
    since: Option<SystemTime>,
    /// The last test that has not shown enough.
    tested: Option<SystemTime>,
}

/// Also if somebody has set the clock back.
fn is_old(since: Option<SystemTime>, lasts: Duration) -> bool {
    since
        .and_then(|since| since.elapsed().ok())
        .is_none_or(|time| time >= lasts)
}

#[derive(Default)]
struct Flow {
    received: u64,
    /// The bytes of the downloads. They need the connection too, but no video waits for them.
    downloaded: u64,
    /// How long the app has waited for the rest of an answer, without the wait of now.
    waited: Duration,
    /// mpv loads two pieces of a converted video at the same time. That is one wait.
    waiting: usize,
    since: Option<Instant>,
}

/// What comes from one server.
#[derive(Default)]
pub(crate) struct Line {
    flow: Mutex<Flow>,
    /// The bytes of small pictures and the seconds that they took.
    small: Mutex<(u64, f64)>,
    known: Mutex<HashMap<Option<IpAddr>, Known>>,
}

impl Line {
    fn with_known<T>(&self, change: impl FnOnce(&mut Known) -> T) -> T {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        change(known.entry(own_address()).or_default())
    }

    pub(crate) fn speed(&self) -> Speed {
        self.with_known(|known| match known.speed {
            _ if is_old(known.since, LASTS) => Speed::Unknown,
            Speed::About(speed) if is_old(known.since, AGAIN) => Speed::AtLeast(speed),
            speed => speed,
        })
    }

    /// For a connection that has got slower than all of that.
    pub(crate) fn forget(&self) {
        self.with_known(|known| *known = Known::default());
    }

    pub(crate) fn note(&self, new: Speed) {
        let old = self.speed();
        let speed = old.with(new);
        if speed != old {
            let is_still_slow = matches!((speed, new), (Speed::About(_), Speed::AtLeast(_)));
            self.with_known(|known| {
                known.speed = speed;
                if !is_still_slow {
                    known.since = Some(SystemTime::now());
                }
            });
        }
    }

    fn flow(&self) -> MutexGuard<'_, Flow> {
        self.flow.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The bytes that have come and the seconds that the app has waited for them, then the bytes of the downloads.
    pub(crate) fn totals(&self) -> (u64, f64, u64) {
        let flow = self.flow();
        let now = flow.since.map_or(Duration::ZERO, |since| since.elapsed());
        (flow.received, (flow.waited + now).as_secs_f64(), flow.downloaded)
    }

    /// The bytes of everything that shares the connection.
    fn all(&self) -> u64 {
        let flow = self.flow();
        flow.received + flow.downloaded
    }

    #[cfg(test)]
    pub(crate) fn receive(&self, bytes: u64, waited: Duration) {
        let mut flow = self.flow();
        flow.received += bytes;
        flow.waited += waited;
    }

    pub(super) fn count<R: Read>(&self, body: R) -> Counted<'_, R> {
        Counted { line: self, body }
    }

    /// Reads a picture to its end. Others that come at the same time count too, because they share the connection.
    pub(super) fn read_picture(&self, body: impl Read) -> io::Result<Vec<u8>> {
        let mut body = self.count(body);
        let (mut bytes, mut chunk) = (Vec::new(), [0; 16 << 10]);
        let (start, mut reads) = (Instant::now(), Vec::new());
        loop {
            let length = body.read(&mut chunk)?;
            if length == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[..length]);
            reads.push((start.elapsed().as_secs_f64(), self.all()));
        }
        if let Some(speed) = fastest(&reads).or_else(|| self.with_small(&reads)) {
            self.note(Speed::AtLeast(speed));
        }
        Ok(bytes)
    }

    fn with_small(&self, reads: &[(f64, u64)]) -> Option<u64> {
        let (first, last) = (reads.first()?, reads.last()?);
        let mut small = self.small.lock().unwrap_or_else(PoisonError::into_inner);
        small.0 += last.1 - first.1;
        small.1 += last.0 - first.0;
        let (received, time) = *small;
        if received < SAMPLE || time <= 0. {
            return None;
        }
        *small = Default::default();
        Some(bits(received, time))
    }
}

pub(super) struct Counted<'a, R> {
    line: &'a Line,
    body: R,
}

impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let mut flow = self.line.flow();
        flow.waiting += 1;
        flow.since.get_or_insert_with(Instant::now);
        drop(flow);
        let length = self.body.read(buffer);
        let mut flow = self.line.flow();
        flow.received += *length.as_ref().unwrap_or(&0) as u64;
        flow.waiting -= 1;
        if flow.waiting == 0 {
            let waited = flow.since.take().map(|since| since.elapsed());
            flow.waited += waited.unwrap_or_default();
        }
        length
    }
}

/// The answer with a file of the downloads.
pub(super) struct Download<R>(pub Client, pub R);

impl<R: Read> Read for Download<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let length = self.1.read(buffer)?;
        self.0.line().flow().downloaded += length as u64;
        Ok(length)
    }
}

impl Client {
    pub(crate) fn line(&self) -> &Line {
        &self.inner.line
    }

    /// Loads test data until `end`, unless a test has not shown enough a moment ago.
    pub(crate) fn test_speed(&self, end: Instant, is_enough: impl Fn(u64) -> bool) {
        let line = self.line();
        if !line.with_known(|known| is_old(known.tested, AGAIN)) {
            return;
        }
        let mut start = Instant::now();
        let mut speed = self.ask_speed(end);
        let mut time = start.elapsed();
        // A short gap makes a fast connection look like a slow one, so it is asked again as long as there is time for
        // all of the data. What comes in a shorter time says little.
        while matches!(speed, Speed::About(bits) if !is_enough(bits)) && Instant::now() + time < end {
            start = Instant::now();
            let again = self.ask_speed(end);
            time = time.max(start.elapsed());
            if again.bits() > speed.bits() {
                speed = again;
            }
        }
        if is_enough(speed.bits()) {
            speed = Speed::AtLeast(speed.bits());
        } else {
            line.with_known(|known| known.tested = Some(SystemTime::now()));
        }
        line.note(speed);
    }

    /// What else comes at the same time counts too.
    fn ask_speed(&self, end: Instant) -> Speed {
        let (line, limit) = (self.line(), end.saturating_duration_since(Instant::now()));
        let Ok(mut url) = self.resolve("Playback/BitrateTest") else {
            return Speed::Unknown;
        };
        url.query_pairs_mut().append_pair("Size", TEST_SIZE);
        let request = Request::get(url.as_str())
            .header(header::AUTHORIZATION, self.authorization())
            .header(header::ACCEPT_ENCODING, "identity")
            .body(());
        let Some(request) = request.ok().filter(|_| !limit.is_zero()) else {
            return Speed::Unknown;
        };
        let request = self.agent.configure_request(request).timeout_global(Some(limit));
        let answer = self.agent.run(request.build());
        let Some(response) = answer.ok().filter(|response| response.status().is_success()) else {
            return Speed::Unknown;
        };
        let mut body = line.count(response.into_body().into_reader());
        let (start, mut chunk) = (Instant::now(), [0; 8 << 10]);
        let (mut reads, mut received) = (Vec::new(), 0);
        while let Ok(length @ 1..) = body.read(&mut chunk) {
            received += length as u64;
            reads.push((start.elapsed().as_secs_f64(), received, line.all() - received));
        }
        tested_speed(&reads)
    }
}

/// `reads` has the seconds since the start and all the bytes until then. TCP starts slowly, so the best part counts.
fn fastest(reads: &[(f64, u64)]) -> Option<u64> {
    let mut from = 0;
    let speeds = (1..reads.len()).filter_map(|to| {
        while reads[to].1 - reads[from + 1].1 >= SAMPLE {
            from += 1;
        }
        let (time, received) = (reads[to].0 - reads[from].0, reads[to].1 - reads[from].1);
        (received >= SAMPLE && time > 0.).then(|| bits(received, time))
    });
    speeds.max()
}

/// `reads` has the seconds since the start, all the bytes of the test until then and those of everything else.
fn tested_speed(reads: &[(f64, u64, u64)]) -> Speed {
    let (Some(first), Some(last)) = (reads.first(), reads.last()) else {
        return Speed::Unknown;
    };
    let half = (last.0 - first.0) / 2.;
    let all = last.1 - first.1 + last.2 - first.2;
    if all < LEAST_TEST || half <= 0. {
        return Speed::Unknown;
    }
    let next = reads.partition_point(|read| read.0 <= first.0 + half);
    let (before, after) = (reads[next - 1], reads[next]);
    // The rest goes on when nothing of the test comes.
    let part = (first.0 + half - before.0) / (after.0 - before.0);
    let others = before.2 - first.2 + ((after.2 - before.2) as f64 * part) as u64;
    let middle = before.1 - first.1 + others;
    let (early, late) = (bits(middle, half), bits(all - middle, half));
    // With a long delay it still gets faster after a second.
    if late > early + early / 2 {
        Speed::AtLeast(late)
    } else {
        Speed::About(late)
    }
}

pub(crate) fn bits(bytes: u64, seconds: f64) -> u64 {
    (bytes as f64 * 8. / seconds) as u64
}

/// The address of this device, which is another one in another network. Nothing is sent for it.
fn own_address() -> Option<IpAddr> {
    let address = |own: IpAddr, other: IpAddr| {
        let socket = UdpSocket::bind((own, 0))?;
        socket.connect((other, 9))?;
        io::Result::Ok(socket.local_addr()?.ip())
    };
    let documentation = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1);
    address(Ipv4Addr::UNSPECIFIED.into(), Ipv4Addr::new(192, 0, 2, 1).into())
        .or_else(|_| address(Ipv6Addr::UNSPECIFIED.into(), documentation.into()))
        .ok()
}

#[cfg(test)]
mod tests {
    use super::super::tests::{fake_server, reply, signed_in, test_data};
    use super::*;

    const MBPS: u64 = 1_000_000;

    #[test]
    fn the_highest_speed_counts_until_a_test_says_less() {
        let known = |speeds: &[Speed]| speeds.iter().fold(Speed::Unknown, |old, new| old.with(*new));
        let [least, about] = [Speed::AtLeast, Speed::About].map(|kind| move |speed: u64| kind(speed * MBPS));
        assert_eq!(known(&[least(9), least(40), least(20)]), least(40));
        assert_eq!(known(&[least(40), about(8)]), about(8));
        assert_eq!(known(&[about(8), least(3), Speed::Unknown]), about(8));
        // The picture was a little faster than the test. The connection is still the slow one.
        assert_eq!(known(&[about(8), least(10)]), about(10));
        assert_eq!(known(&[about(8), least(50)]), least(50));
        assert_eq!(known(&[about(8), about(4)]), about(4));
    }

    #[test]
    fn a_speed_lasts_for_an_hour() {
        let line = Line::default();
        line.note(Speed::About(MBPS));
        assert_eq!(line.speed(), Speed::About(MBPS));
        let wait = |time| line.with_known(|known| known.since = known.since.and_then(|since| since.checked_sub(time)));
        wait(AGAIN);
        assert_eq!(line.speed(), Speed::AtLeast(MBPS), "it can have got faster");
        line.note(Speed::About(MBPS));
        wait(AGAIN / 2);
        // A little more does not make that younger.
        line.note(Speed::AtLeast(MBPS + 1));
        assert_eq!(line.speed(), Speed::About(MBPS + 1));
        wait(AGAIN / 2);
        assert_eq!(line.speed(), Speed::AtLeast(MBPS + 1));
        wait(LASTS);
        assert_eq!(line.speed(), Speed::Unknown);
        line.note(Speed::AtLeast(MBPS / 2));
        assert_eq!(line.speed(), Speed::AtLeast(MBPS / 2));
    }

    /// The bytes that came in tenths of a second.
    fn tested(tenths: &[u64]) -> Speed {
        let mut all = 0;
        let read = |(at, bytes): (usize, &u64)| {
            all += bytes;
            (at as f64 / 10., all, 0)
        };
        tested_speed(&tenths.iter().enumerate().map(read).collect::<Vec<_>>())
    }

    #[test]
    fn a_test_that_still_gets_faster_shows_only_the_least() {
        assert_eq!(tested(&[100_000; 9]), Speed::About(8 * MBPS));
        // The first bytes came at once, and the rest had to wait.
        let mut early = [100_000; 9];
        early[..3].fill(900_000);
        assert_eq!(tested(&early), Speed::About(8 * MBPS));
        let doubling = [14, 0, 0, 28, 0, 0, 56, 0, 0].map(|size| size * 1000);
        assert!(matches!(tested(&doubling), Speed::AtLeast(_)));
        for nothing in [&[][..], &[5_000_000], &[100_000, 1000, 1000]] {
            assert_eq!(tested(nothing), Speed::Unknown);
        }
    }

    #[test]
    fn a_video_goes_on_while_the_test_waits() {
        // 8 Mbps come all the time. The test gets a part of it at the start and at the end.
        let reads = [(0., 0, 0), (0.1, 50_000, 50_000), (1., 100_000, 900_000)];
        let speed = tested_speed(&reads).bits();
        assert!((7 * MBPS..9 * MBPS).contains(&speed), "{speed}");
    }

    #[test]
    fn the_best_part_of_a_picture_shows_the_speed() {
        let slow_start = [
            (0.0, 14_000),
            (0.1, 42_000),
            (0.2, 98_000),
            (0.3, 198_000),
            (0.4, 298_000),
        ];
        assert_eq!(fastest(&slow_start), Some(8 * MBPS));
        // The first bytes have waited for the app, so nobody knows how long they took.
        assert_eq!(fastest(&[(0.0, 500_000), (0.1, 550_000)]), None);
        assert_eq!(fastest(&[]), None);
    }

    /// Every read takes 20 ms.
    struct Slow(usize);

    impl Read for Slow {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            std::thread::sleep(Duration::from_millis(20));
            self.0 = self.0.saturating_sub(1);
            Ok(if self.0 == 0 { 0 } else { buffer.len() })
        }
    }

    struct Endless<F>(F);

    impl<F: FnMut(&mut [u8]) -> usize> Read for Endless<F> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            Ok((self.0)(buffer))
        }
    }

    #[test]
    fn two_answers_at_the_same_time_are_one_wait() {
        let (line, start) = (Line::default(), Instant::now());
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| io::copy(&mut line.count(Slow(10)), &mut io::sink()));
            }
        });
        let (received, waited, _) = line.totals();
        assert!(received > 0 && waited > 0.1 && waited <= start.elapsed().as_secs_f64());
        assert_eq!(line.totals().1, waited, "nobody waits any more");
    }

    #[test]
    fn small_pictures_show_the_speed_together() {
        let line = Line::default();
        let small = [(0.0, 14_000), (0.04, 54_000)];
        assert_eq!([(); 2].map(|()| line.with_small(&small)), [None; 2]);
        assert_eq!(line.with_small(&small), Some(8 * MBPS));
        assert_eq!(line.with_small(&small), None);
        assert_eq!(line.with_small(&[]), None);
    }

    /// The size of a picture, and what it shows about the connection.
    fn load(answer: impl Fn(&str, &str) -> String + Send + 'static) -> (usize, Speed) {
        let (base, _) = fake_server(answer);
        let client = signed_in(&base);
        let bytes = client.fetch(&format!("{base}/Items/a/Images/Primary")).unwrap();
        (bytes.len(), client.line().speed())
    }

    #[test]
    fn pictures_show_the_speed_when_enough_has_come() {
        let sized = |size: usize| move |_: &str, _: &str| reply("200 OK", &"x".repeat(size));
        assert_eq!(load(sized(60_000)), (60_000, Speed::Unknown));
        let (size, known) = load(sized(900_000));
        assert!(
            size == 900_000 && matches!(known, Speed::AtLeast(speed) if speed > MBPS),
            "{known:?}"
        );
        let (base, _) = fake_server(sized(60_000));
        let client = signed_in(&base);
        for _ in 0..3 {
            client.fetch(&format!("{base}/a")).unwrap();
        }
        assert_ne!(client.line().speed(), Speed::Unknown);
        // Without a length it can have been larger on its way.
        let unknown = |_: &str, _: &str| format!("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{}", "x".repeat(900_000));
        assert_eq!(load(unknown), (900_000, Speed::Unknown));
        // Another server has another connection.
        let (other, _) = fake_server(sized(900_000));
        let client = signed_in("http://192.0.2.1");
        assert_eq!(client.fetch(&other).unwrap().len(), 900_000);
        assert_eq!(client.line().speed(), Speed::Unknown);
    }

    /// What tests show about a server, and how often it was asked. Each needs so many Mbps. The app has a second for one.
    fn test_with(answer: impl Fn(usize) -> String + Send + 'static, needs: &[u64]) -> (Client, Vec<usize>) {
        test_within(Duration::from_secs(1), answer, needs)
    }

    /// The same with more time, for computers that have other work to do.
    fn test_within(
        time: Duration,
        answer: impl Fn(usize) -> String + Send + 'static,
        needs: &[u64],
    ) -> (Client, Vec<usize>) {
        let count = std::cell::Cell::new(0);
        let (base, log) = fake_server(move |line, _| {
            assert!(line.starts_with("GET /stable/Playback/BitrateTest?Size=2000000 "));
            answer(count.replace(count.get() + 1))
        });
        let client = signed_in(&base);
        let ask = |needed: &u64| {
            client.test_speed(Instant::now() + time, |speed| speed >= needed * MBPS);
            log.lock().unwrap().len()
        };
        let asked = needs.iter().map(ask).collect();
        (client, asked)
    }

    #[test]
    fn a_fast_connection_with_a_gap_is_not_a_slow_one() {
        let has_gap = |n| {
            if n < 2 {
                test_data("Gap: 200")
            } else {
                test_data("X: y")
            }
        };
        let (client, asked) = test_within(Duration::from_secs(20), has_gap, &[110]);
        assert_eq!(asked, [3]);
        let known = client.line().speed();
        assert!(
            matches!(known, Speed::AtLeast(speed) if speed > 110 * MBPS),
            "{known:?}"
        );
        // The better one counts.
        let gaps = |n| test_data(if n == 0 { "Gap: 100" } else { "Gap: 500" });
        let known = test_with(gaps, &[110]).0.line().speed();
        assert!(matches!(known, Speed::About(speed) if speed > 12 * MBPS), "{known:?}");
        // One test can have a gap, so it is no proof that the connection cannot do more.
        let has_gap = |_| test_data("Gap: 200");
        assert!(matches!(test_with(has_gap, &[1]).0.line().speed(), Speed::AtLeast(_)));
        let (client, asked) = test_within(Duration::from_secs(3), has_gap, &[1, 110]);
        assert!(asked[0] == 1 && asked[1] > 2, "{asked:?}");
        let known = client.line().speed();
        assert!(matches!(known, Speed::About(speed) if speed < 110 * MBPS), "{known:?}");
    }

    #[test]
    fn a_slow_connection_takes_a_second_at_most_and_is_asked_again_after_some_time() {
        let start = Instant::now();
        let (client, asked) = test_with(|_| test_data("Rate: 8000000"), &[26, 26]);
        assert!(start.elapsed() < Duration::from_millis(1900), "{:?}", start.elapsed());
        let known = client.line().speed();
        assert!(matches!(known, Speed::About(speed) if speed < 12 * MBPS), "{known:?}");
        let before = asked[0];
        assert_eq!(asked[1], before, "a moment later");

        let line = client.line();
        line.with_known(|known| {
            known.since = known.since.and_then(|since| since.checked_sub(AGAIN));
            known.tested = known.since;
        });
        assert!(matches!(line.speed(), Speed::AtLeast(_)));
        client.test_speed(start, |_| false);
        assert!(!line.with_known(|known| is_old(known.tested, AGAIN)));
    }

    #[test]
    fn a_server_without_test_data_shows_nothing() {
        let (client, asked) = test_with(|_| reply("404 Not Found", ""), &[26, 26]);
        assert_eq!((client.line().speed(), asked), (Speed::Unknown, vec![1, 1]));
    }

    #[test]
    fn a_test_counts_what_else_comes_at_the_same_time() {
        let (base, _) = fake_server(|_, _| test_data("Rate: 8000000"));
        let client = signed_in(&base);
        let (end, is_over) = (Instant::now() + Duration::from_secs(1), AtomicBool::new(false));
        std::thread::scope(|scope| {
            let slow = |buffer: &mut [u8]| {
                std::thread::sleep(Duration::from_millis(1));
                if is_over.load(Ordering::Relaxed) {
                    0
                } else {
                    buffer.len()
                }
            };
            let mut other = Download(client.clone(), Endless(slow));
            scope.spawn(move || io::copy(&mut other, &mut io::sink()));
            client.test_speed(end, |_| false);
            is_over.store(true, Ordering::Relaxed);
        });
        let known = client.line().speed();
        assert!(known.bits() > 16 * MBPS, "{known:?}");
        // The video did not wait for the download.
        let (received, _, downloaded) = client.line().totals();
        assert!(received <= 2 << 20 && downloaded > received, "{received} {downloaded}");
    }
}
