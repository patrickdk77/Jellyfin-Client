//! The screen and the sound of the phone. A desktop has nothing of this.

pub(super) fn brightness() -> Option<f32> {
    None
}

pub(super) fn set_brightness(_: Option<f32>) {}

pub(super) fn volume() -> Option<f32> {
    None
}

pub(super) fn set_volume(_: f32) {}

pub(super) fn is_rotation_locked() -> bool {
    false
}

pub(super) fn turn(_: Option<bool>) {}

pub(super) fn show_bars(_: [bool; 3]) {}
