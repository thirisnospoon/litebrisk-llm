//! Short motion: menus and pages fade in, the text cursor fades and slides. Nothing moves when
//! the user or Windows turned animations off, and nothing is drawn once a motion is over.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    Animation, AnimationExt, AnyElement, Context, ElementId, IntoElement, Pixels, Point, Styled,
    Task, Window, ease_out_quint, point, px,
};

static REDUCED: AtomicBool = AtomicBool::new(false);

const MENU: Duration = Duration::from_millis(120);
const PAGE: Duration = Duration::from_millis(150);

/// The cursor is on for half of a period and off for the other half; the fades take part of
/// each.
const BLINK: f32 = 1000.;
const SOLID_UNTIL: f32 = 430.;
const FADE: f32 = 140.;
const FADE_FRAME: Duration = Duration::from_millis(33);
/// Then it stays on, so that a window left alone draws nothing.
const BLINKS: f32 = 4.;
const SLIDE: Duration = Duration::from_millis(60);

/// Turns motion off, for everyone, or leaves it to Windows.
pub(crate) fn reduce(reduced: bool) {
    REDUCED.store(reduced, Ordering::Relaxed);
}

fn enabled() -> bool {
    !REDUCED.load(Ordering::Relaxed) && platform::window::animations_on()
}

/// `e` fades in and settles upward when it first appears.
pub(crate) fn menu_in<E: IntoElement + Styled + 'static>(e: E) -> AnyElement {
    enter("menu-in", e, MENU, 4.)
}

/// The same for a page, each time `visit` changes.
pub(crate) fn page_in<E: IntoElement + Styled + 'static>(visit: u64, e: E) -> AnyElement {
    enter(("page-in", visit), e, PAGE, 6.)
}

fn enter<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    e: E,
    takes: Duration,
    rise: f32,
) -> AnyElement {
    if !enabled() {
        return e.into_any_element();
    }
    let animation = Animation::new(takes).with_easing(ease_out_quint());
    e.relative()
        .with_animation(id, animation, move |e, t| {
            e.opacity(t).top(px((1. - t) * rise))
        })
        .into_any_element()
}

/// The text cursor of one field.
#[derive(Default)]
pub(crate) struct Caret {
    /// Where it is in the text, and how long the text is: any change makes it solid again.
    key: (usize, usize),
    since: Option<Instant>,
    slide: Option<Slide>,
    wake: Option<Task<()>>,
}

#[derive(Clone, Copy)]
struct Slide {
    from: Point<Pixels>,
    to: Point<Pixels>,
    start: Instant,
}

impl Slide {
    fn over(&self, now: Instant) -> bool {
        self.from == self.to || now.duration_since(self.start) >= SLIDE
    }

    fn at(&self, now: Instant) -> Point<Pixels> {
        let t = now.duration_since(self.start).as_secs_f32() / SLIDE.as_secs_f32();
        let k = 1. - (1. - t.clamp(0., 1.)).powi(3);
        point(
            self.from.x + (self.to.x - self.from.x) * k,
            self.from.y + (self.to.y - self.from.y) * k,
        )
    }
}

impl Caret {
    /// Where to draw the cursor that belongs at `to`, and how opaque. Asks for the next frame
    /// it needs.
    pub(crate) fn look<T: 'static>(
        &mut self,
        key: (usize, usize),
        to: Point<Pixels>,
        window: &Window,
        cx: &mut Context<T>,
    ) -> (Point<Pixels>, f32) {
        self.wake = None;
        if !enabled() {
            self.since = None;
            self.slide = None;
            return (to, 1.);
        }
        let now = Instant::now();
        let since = match self.since {
            Some(since) if self.key == key => since,
            _ => now,
        };
        self.since = Some(since);
        self.key = key;
        let slide = match self.slide {
            Some(slide) if slide.to == to => slide,
            // Moved again: it goes on from where it is drawn now.
            Some(slide) => Slide {
                from: slide.at(now),
                to,
                start: now,
            },
            None => Slide {
                from: to,
                to,
                start: now,
            },
        };
        self.slide = Some(slide);
        if !slide.over(now) {
            window.request_animation_frame();
            return (slide.at(now), 1.);
        }
        if !platform::window::cursor_blinks() {
            return (to, 1.);
        }
        let (alpha, still) = blink_at(now.duration_since(since).as_secs_f32() * 1000.);
        if let Some(wait) = still {
            self.wake = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            }));
        }
        (to, alpha)
    }

    /// The field lost the keyboard: nothing to draw or wake for.
    pub(crate) fn hide(&mut self) {
        *self = Self::default();
    }
}

/// How opaque the cursor is `ms` after it last moved, and when that changes next; `None` when
/// it stays.
fn blink_at(ms: f32) -> (f32, Option<Duration>) {
    if ms >= BLINK * BLINKS {
        return (1., None);
    }
    let t = ms % BLINK;
    let (faded, back) = (SOLID_UNTIL + FADE, BLINK - FADE);
    let after = |ms: f32| Some(Duration::from_secs_f32(ms.max(1.) / 1000.));
    if t < SOLID_UNTIL {
        (1., after(SOLID_UNTIL - t))
    } else if t < faded {
        (1. - smoothstep((t - SOLID_UNTIL) / FADE), Some(FADE_FRAME))
    } else if t < back {
        (0., after(back - t))
    } else {
        (smoothstep((t - back) / FADE), Some(FADE_FRAME))
    }
}

fn smoothstep(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cursor_fades_out_and_back_then_rests() {
        assert_eq!(blink_at(0.).0, 1.);
        let half = blink_at(SOLID_UNTIL + FADE / 2.);
        assert!((half.0 - 0.5).abs() < 0.01 && half.1 == Some(FADE_FRAME));
        assert_eq!(blink_at(700.).0, 0.);
        assert!(blink_at(BLINK - 1.).0 > 0.95);
        assert_eq!(blink_at(BLINK * BLINKS), (1., None));
    }

    #[test]
    fn a_slide_ends_where_it_was_going() {
        let start = Instant::now();
        let slide = Slide {
            from: point(px(0.), px(0.)),
            to: point(px(80.), px(20.)),
            start,
        };
        assert_eq!(slide.at(start), slide.from);
        assert!(!slide.over(start));
        assert!(slide.over(start + SLIDE));
        assert_eq!(slide.at(start + SLIDE), slide.to);
    }
}
