//! Bagel's few motions (docs/design-principles.md). Everything goes through GPUI's animation
//! APIs, which jump to the end when the system's reduced-motion switch is on (the kit reads it at
//! launch). Motion never blocks input: clicks land on the real element while it plays.

use std::time::Duration;

use gpui_kit::base::{MotionReveal, Presence, Transition};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, ElementId, IntoElement, ParentElement as _,
    Styled as _, Svg, Transformation, Window, div, ease_out_quint, size,
};

/// Pops and reveals. Hover and navigation stay instant (frequency of use).
pub const BASE: Duration = Duration::from_millis(180);

/// How far a pop grows at its peak.
const POP: f32 = 0.25;

/// The scale of a pop `delta` of the way through: up and back, never past 1 + `POP`.
fn pop_scale(delta: f32) -> f32 {
    1.0 + POP * (std::f32::consts::PI * delta).sin()
}

/// Pops an icon once to confirm a deliberate action. `key` must change with the state it
/// confirms (a status, a tick), so the pop plays when that changes and not on every render.
pub fn pop(icon: Svg, key: impl Into<ElementId>) -> impl IntoElement {
    icon.with_animation(
        key,
        Animation::new(BASE).with_easing(ease_out_quint()),
        |icon, delta| {
            let s = pop_scale(delta);
            icon.with_transformation(Transformation::scale(size(s, s)))
        },
    )
}

/// A clipped reveal for a panel opening in place. It opens with motion and closes at once:
/// a panel's content is gone when it closes, and closing should never wait.
pub fn reveal(
    id: impl Into<ElementId>,
    child: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id: ElementId = id.into();
    let sample = Presence::new(id.clone(), true)
        .transition(Transition::new(BASE).ease(ease_out_quint()))
        .sample(window, cx);
    // the reveal lays its child out on its own: full width, or it shrinks to its content
    let child = div().w_full().child(child).into_any_element();
    MotionReveal::new(id, sample.progress, child).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pop_goes_up_and_comes_back() {
        assert!((pop_scale(0.0) - 1.0).abs() < 1e-6);
        assert!((pop_scale(0.5) - 1.25).abs() < 1e-6);
        assert!((pop_scale(1.0) - 1.0).abs() < 1e-5);
    }
}
