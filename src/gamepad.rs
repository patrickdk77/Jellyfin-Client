use gilrs::{
    Axis, Button, EventType, Gilrs,
    ev::filter::{Filter, axis_dpad_to_button},
};
use std::time::{Duration, Instant};

const REPEAT_AFTER: Duration = Duration::from_millis(400);
const REPEAT_EVERY: Duration = Duration::from_millis(120);

/// The names that Android gives the same buttons.
fn name(button: Button) -> Option<&'static str> {
    Some(match button {
        Button::South => "gamepad a",
        Button::East => "gamepad b",
        Button::West => "gamepad x",
        Button::North => "gamepad y",
        Button::LeftTrigger => "gamepad l1",
        Button::LeftTrigger2 => "gamepad l2",
        Button::RightTrigger => "gamepad r1",
        Button::RightTrigger2 => "gamepad r2",
        Button::LeftThumb => "gamepad left stick",
        Button::RightThumb => "gamepad right stick",
        Button::Start => "gamepad start",
        Button::Select => "gamepad select",
        Button::DPadUp => "up",
        Button::DPadDown => "down",
        Button::DPadLeft => "left",
        Button::DPadRight => "right",
        _ => return None,
    })
}

fn is_arrow(key: &str) -> bool {
    matches!(key, "up" | "down" | "left" | "right")
}

/// The arrow for a stick. It has to come back further than it went, so that it does not flicker at the limit.
fn stick(x: f32, y: f32, before: Option<&'static str>) -> Option<&'static str> {
    let limit = if before.is_some() { 0.4 } else { 0.6 };
    if x.abs().max(y.abs()) < limit {
        return None;
    }
    Some(match x.abs() > y.abs() {
        true if x > 0. => "right",
        true => "left",
        false if y > 0. => "up",
        false => "down",
    })
}

/// The buttons of all gamepads as names of keys. An arrow repeats while it is held.
pub(super) fn listen() -> flume::Receiver<&'static str> {
    let (keys, pressed) = flume::unbounded();
    let _ = std::thread::Builder::new().name("gamepad".into()).spawn(move || {
        let Ok(mut pads) = Gilrs::new() else { return };
        let mut held: Option<(&str, Instant)> = None;
        let mut tilted = None;
        loop {
            let wait = held.map(|(_, at)| at.saturating_duration_since(Instant::now()));
            let event = pads.next_event_blocking(wait);
            let event = event.filter_ev(&axis_dpad_to_button, &mut pads);
            let key = match event.map(|event| (event.id, event.event)) {
                None => held.as_mut().filter(|(_, at)| *at <= Instant::now()).map(|(key, at)| {
                    *at = Instant::now() + REPEAT_EVERY;
                    *key
                }),
                Some((_, EventType::ButtonPressed(button, _))) => {
                    let key = name(button);
                    held = key
                        .filter(|key| is_arrow(key))
                        .map(|key| (key, Instant::now() + REPEAT_AFTER));
                    key
                }
                Some((_, EventType::ButtonReleased(button, _))) => {
                    held = held.filter(|(key, _)| name(button) != Some(*key));
                    None
                }
                Some((id, EventType::AxisChanged(Axis::LeftStickX | Axis::LeftStickY, ..))) => {
                    let pad = pads.gamepad(id);
                    let now = stick(pad.value(Axis::LeftStickX), pad.value(Axis::LeftStickY), tilted);
                    let key = now.filter(|_| now != tilted);
                    if now != tilted {
                        held = now.map(|key| (key, Instant::now() + REPEAT_AFTER));
                    }
                    tilted = now;
                    key
                }
                Some((_, EventType::Disconnected)) => {
                    (held, tilted) = (None, None);
                    None
                }
                Some(_) => None,
            };
            if let Some(key) = key
                && keys.send(key).is_err()
            {
                return;
            }
        }
    });
    pressed
}

#[cfg(test)]
mod tests {
    use super::{Button, name, stick};

    #[test]
    fn a_stick_is_an_arrow_until_it_is_back() {
        assert_eq!(stick(0.5, 0.3, None), None);
        assert_eq!(stick(0.7, 0.3, None), Some("right"));
        assert_eq!(stick(0.5, 0.3, Some("right")), Some("right"));
        assert_eq!(stick(0.3, 0.2, Some("right")), None);
        assert_eq!(stick(-0.2, -1., Some("left")), Some("down"));
        assert_eq!(stick(-0.2, 0.9, None), Some("up"));
        assert_eq!(stick(-1., 0., None), Some("left"));
    }

    #[test]
    fn every_button_with_a_default_action_has_its_name() {
        let names: Vec<_> = [
            Button::South,
            Button::East,
            Button::West,
            Button::North,
            Button::LeftTrigger,
            Button::LeftTrigger2,
            Button::RightTrigger,
            Button::RightTrigger2,
            Button::LeftThumb,
            Button::RightThumb,
            Button::Start,
            Button::Select,
        ]
        .into_iter()
        .filter_map(name)
        .collect();
        let used = crate::keys::ACTIONS.iter().flat_map(|(_, keys)| keys.iter().copied());
        for key in used.filter(|key| key.starts_with("gamepad")) {
            assert!(names.contains(&key), "{key}");
        }
    }
}
