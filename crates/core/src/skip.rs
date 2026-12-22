use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::api::{MediaSegment, TICKS_PER_SECOND};

const SHORTEST: f64 = 1.0;
const SEEK_JUMP: f64 = 1.5;
const END_MARGIN: f64 = 0.5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkipMode {
    #[default]
    Off,
    Ask,
    Auto,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub auto: bool,
}

pub fn from_server(segments: &[MediaSegment], modes: &BTreeMap<String, SkipMode>) -> Vec<Segment> {
    segments
        .iter()
        .filter_map(|segment| {
            let mode = modes
                .get(&segment.kind)
                .copied()
                .filter(|mode| *mode != SkipMode::Off)?;
            Some(Segment {
                start: segment.start_ticks as f64 / TICKS_PER_SECOND,
                end: segment.end_ticks as f64 / TICKS_PER_SECOND,
                kind: segment.kind.clone(),
                label: String::new(),
                auto: mode == SkipMode::Auto,
            })
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub enum SkipAction {
    Seek { to: f64, segment: Segment },
    Offer(Segment),
    Withdraw,
}

#[derive(Debug, Default)]
pub struct Skipper {
    segments: Vec<(Segment, bool)>,
    offered: Option<Segment>,
    position: Option<f64>,
    seeked: bool,
    own_target: Option<f64>,
}

impl Skipper {
    pub fn set(&mut self, mut segments: Vec<Segment>) {
        segments.retain(|s| s.start.is_finite() && s.end.is_finite() && s.end - s.start.max(0.0) >= SHORTEST);
        segments.sort_by(|a, b| a.start.total_cmp(&b.start));
        let done: Vec<_> = self
            .segments
            .drain(..)
            .filter(|(_, done)| *done)
            .map(|(segment, _)| segment)
            .collect();
        self.segments = segments
            .into_iter()
            .map(|segment| {
                let done = done
                    .iter()
                    .any(|old| old.start == segment.start && old.end == segment.end);
                (segment, done)
            })
            .collect();
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn seeked(&mut self) {
        self.seeked = true;
    }

    pub fn offered(&self) -> Option<&Segment> {
        self.offered.as_ref()
    }

    pub fn accept(&mut self) -> Option<Segment> {
        let segment = self.offered.take()?;
        for (known, done) in &mut self.segments {
            *done |= *known == segment;
        }
        Some(segment)
    }

    pub fn advance(&mut self, position: f64, duration: Option<f64>) -> Option<SkipAction> {
        let previous = self.position.replace(position);
        let own_seek = self
            .own_target
            .is_some_and(|target| (position - target).abs() < SEEK_JUMP);
        if own_seek || self.seeked {
            self.own_target = None;
        }
        let jumped = !own_seek && (self.seeked || previous.is_some_and(|p| position < p || position - p > SEEK_JUMP));
        let went_back = previous.is_some_and(|p| position < p);
        self.seeked = false;
        let inside = |s: &Segment| position >= s.start && position < s.end - END_MARGIN;
        if jumped && previous.is_some() {
            for (segment, done) in &mut self.segments {
                *done |= inside(segment) && (went_back || position > segment.start + SEEK_JUMP);
            }
        }
        let current = self
            .segments
            .iter_mut()
            .find(|(segment, done)| inside(segment) && !(segment.auto && *done));
        let Some((segment, done)) = current else {
            return self.offered.take().map(|_| SkipAction::Withdraw);
        };
        if segment.auto {
            *done = true;
            self.offered = None;
            let to = duration.map_or(segment.end, |duration| segment.end.min(duration));
            self.own_target = Some(to);
            return Some(SkipAction::Seek {
                to,
                segment: segment.clone(),
            });
        }
        if self.offered.as_ref() == Some(segment) {
            return None;
        }
        self.offered = Some(segment.clone());
        Some(SkipAction::Offer(segment.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(start: f64, end: f64, auto: bool) -> Segment {
        Segment {
            start,
            end,
            kind: "Intro".into(),
            label: String::new(),
            auto,
        }
    }

    fn skipper(segments: &[Segment]) -> Skipper {
        let mut skipper = Skipper::default();
        skipper.set(segments.to_vec());
        skipper
    }

    #[test]
    fn auto_segment_is_skipped_once() {
        let mut s = skipper(&[segment(10.0, 40.0, true)]);
        assert_eq!(s.advance(9.9, None), None);
        assert!(matches!(s.advance(10.0, None), Some(SkipAction::Seek { to: 40.0, .. })));
        s.seeked();
        assert_eq!(s.advance(40.0, None), None);
        s.seeked();
        assert_eq!(s.advance(20.0, None), None);
        assert_eq!(s.advance(20.5, None), None);
    }

    #[test]
    fn seeking_back_into_an_unskipped_segment_plays_it() {
        let mut s = skipper(&[segment(10.0, 40.0, true)]);
        assert_eq!(s.advance(100.0, None), None);
        s.seeked();
        assert_eq!(s.advance(15.0, None), None);
        assert_eq!(s.advance(15.2, None), None);
    }

    #[test]
    fn a_skip_can_lead_into_the_next_one() {
        let mut s = skipper(&[segment(10.0, 40.0, true), segment(30.0, 60.0, true)]);
        assert!(matches!(s.advance(10.0, None), Some(SkipAction::Seek { to: 40.0, .. })));
        assert_eq!(s.advance(10.1, None), None);
        s.seeked();
        assert!(matches!(s.advance(40.0, None), Some(SkipAction::Seek { to: 60.0, .. })));
    }

    #[test]
    fn playing_into_a_segment_from_the_start_or_a_resume_skips() {
        let mut s = skipper(&[segment(0.0, 30.0, true)]);
        assert!(matches!(s.advance(0.0, None), Some(SkipAction::Seek { .. })));
        let mut s = skipper(&[segment(0.0, 30.0, true)]);
        assert!(matches!(s.advance(12.0, None), Some(SkipAction::Seek { .. })));
    }

    #[test]
    fn an_offer_shows_and_goes_away() {
        let mut s = skipper(&[segment(10.0, 20.0, false)]);
        assert_eq!(s.advance(9.0, None), None);
        assert!(matches!(s.advance(10.1, None), Some(SkipAction::Offer(_))));
        assert_eq!(s.advance(11.0, None), None);
        assert_eq!(s.advance(19.8, None), Some(SkipAction::Withdraw));
        s.seeked();
        assert!(matches!(s.advance(12.0, None), Some(SkipAction::Offer(_))));
        assert_eq!(s.accept().unwrap().end, 20.0);
        assert!(s.offered().is_none());
    }

    #[test]
    fn segments_can_arrive_late_and_be_sent_again() {
        let mut s = skipper(&[]);
        assert_eq!(s.advance(12.0, None), None);
        s.set(vec![segment(10.0, 40.0, true)]);
        assert!(matches!(s.advance(12.2, None), Some(SkipAction::Seek { .. })));
        s.set(vec![segment(10.0, 40.0, true)]);
        s.seeked();
        assert_eq!(s.advance(13.0, None), None);
    }

    #[test]
    fn broken_segments_are_dropped_and_the_end_is_capped() {
        let mut s = skipper(&[
            segment(5.0, 5.2, true),
            segment(9.0, 3.0, true),
            segment(f64::NAN, 3.0, true),
            segment(50.0, 900.0, true),
        ]);
        assert_eq!(s.segments.len(), 1);
        assert!(matches!(
            s.advance(50.0, Some(60.0)),
            Some(SkipAction::Seek { to: 60.0, .. })
        ));
    }

    #[test]
    fn server_segments_follow_the_chosen_mode() {
        let server = ["Intro", "Outro", "Commercial"].map(|kind| MediaSegment {
            kind: kind.into(),
            start_ticks: 10_000_000,
            end_ticks: 50_000_000,
            ..Default::default()
        });
        let modes = [
            ("Intro".to_owned(), SkipMode::Auto),
            ("Outro".to_owned(), SkipMode::Ask),
        ]
        .into();
        let segments = from_server(&server, &modes);
        assert_eq!(
            segments.iter().map(|s| (s.start, s.end, s.auto)).collect::<Vec<_>>(),
            [(1.0, 5.0, true), (1.0, 5.0, false)]
        );
    }
}
