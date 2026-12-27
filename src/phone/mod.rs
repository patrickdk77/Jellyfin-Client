//! What a phone and a tablet draw in their own way, and what a finger does there. `docs/architecture.md` has the rules.

#[cfg(not(target_os = "android"))]
mod device;
mod player;
mod sheet;
mod touch;

#[cfg(target_os = "android")]
use crate::android as device;

pub(super) use player::Controls;

use super::*;

/// A phone or a tablet, and not a TV.
pub(super) fn is_phone() -> bool {
    cfg!(mobile) && !is_tv()
}

/// The narrower side of a screen that has the sizes of a tablet, in dp.
const TABLET: f32 = 600.;
/// The five buttons on the picture need this width. In a narrower window everything gets smaller.
const LEAST: f32 = 288.;

/// The window and the sizes that belong to it. A dp is a pixel of the design, whatever the scale in the settings is.
#[derive(Clone, Copy, Debug)]
pub(super) struct Screen {
    size: Size<Pixels>,
    /// What the camera, the round corners and the bars of the system need.
    safe: Edges<Pixels>,
    /// How many pixels a dp has.
    unit: f32,
    rem: Pixels,
}

impl Screen {
    pub(super) fn of(window: &Window) -> Self {
        let size = window.viewport_size();
        Self::new(size, window.insets().safe_area, window.rem_size())
    }

    fn new(size: Size<Pixels>, safe: Edges<Pixels>, rem: Pixels) -> Self {
        let unit = (rem / px(16.)).min(size.width / px(LEAST)).max(0.1);
        Self { size, safe, unit, rem }
    }

    fn dp(&self, size: f32) -> Pixels {
        px(size * self.unit)
    }

    pub(super) fn is_upright(&self) -> bool {
        self.size.height > self.size.width
    }

    pub(super) fn is_tablet(&self) -> bool {
        self.size.width.min(self.size.height) >= self.dp(TABLET)
    }

    /// The size for a phone or the one for a tablet.
    fn pick(&self, phone: f32, tablet: f32) -> Pixels {
        self.dp(if self.is_tablet() { tablet } else { phone })
    }

    /// The camera can be at the left or at the right. Both sides are the same, so that the middle is in the middle.
    fn side(&self) -> Pixels {
        self.safe.left.max(self.safe.right)
    }
}
