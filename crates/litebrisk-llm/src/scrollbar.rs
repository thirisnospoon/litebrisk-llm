//! Scrollbars. GPUI scrolls without drawing one. The bar lies over the right edge: the thumb
//! drags, and a press beside it moves a page towards the press.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    App, Bounds, CursorStyle, DispatchPhase, Div, ElementId, Hitbox, HitboxBehavior, Hsla,
    InteractiveElement, IntoElement, ListOffset, ListState, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, RenderOnce, ScrollHandle, Stateful,
    StatefulInteractiveElement, Styled, UniformListScrollHandle, Window, canvas, div, fill, point,
    px, size,
};

use crate::theme::Theme;

const BAR: f32 = 12.;
const MIN_THUMB: f32 = 28.;

/// How far something is scrolled, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Metrics {
    top: f32,
    max: f32,
    view: f32,
}

impl Metrics {
    fn new(offset: Pixels, max: Pixels, view: Pixels) -> Option<Self> {
        let (max, view) = (f32::from(max), f32::from(view));
        (max > 0.5 && view > 0.).then(|| Self {
            top: (-f32::from(offset)).clamp(0., max),
            max,
            view,
        })
    }

    /// The thumb's top and height on a track `track` long.
    fn thumb(self, track: f32) -> (f32, f32) {
        let height =
            (track * self.view / (self.max + self.view)).clamp(MIN_THUMB.min(track), track);
        (self.top / self.max * (track - height), height)
    }

    /// Where a thumb whose top is at `y` scrolls to.
    fn at(self, y: f32, track: f32) -> f32 {
        let room = track - self.thumb(track).1;
        if room > 0. {
            (y / room).clamp(0., 1.) * self.max
        } else {
            0.
        }
    }
}

/// What a bar scrolls.
#[derive(Clone)]
enum Source {
    Area(ScrollHandle),
    List(EndList),
}

/// A list that starts at its end. It knows the height only of rows it has drawn, and drawing
/// them all to learn the rest costs too much, so the bar goes by estimates.
#[derive(Clone)]
struct EndList {
    list: ListState,
    /// Whether it is scrolled away from its end, which the list reports only for the wheel.
    away: Rc<Cell<bool>>,
    heights: Rc<[f32]>,
}

impl EndList {
    fn metrics(&self) -> Option<Metrics> {
        // The list draws until the view is full, so when nothing is left over everything fits.
        if self.list.max_offset_for_scrollbar().height <= px(0.5) {
            return None;
        }
        let view = f32::from(self.list.viewport_bounds().size.height);
        // An estimate that says it fits is too low.
        let max = (self.heights.iter().sum::<f32>() - view).max(view * 0.25);
        let top = if self.away.get() {
            let at = self.list.logical_scroll_top();
            let above: f32 = self.heights.iter().take(at.item_ix).sum();
            let row = self.heights.get(at.item_ix).copied().unwrap_or_default();
            above + f32::from(at.offset_in_item).clamp(0., row)
        } else {
            max
        };
        Metrics::new(px(-top), px(max), px(view))
    }

    fn scroll_to(&self, top: f32, max: f32) {
        let away = top < max - 1.;
        self.away.set(away);
        let (item_ix, offset) = if away {
            row_at(&self.heights, top)
        } else {
            (self.heights.len(), 0.)
        };
        self.list.scroll_to(ListOffset {
            item_ix,
            offset_in_item: px(offset),
        });
    }
}

/// The row `top` falls in, and how far into it.
fn row_at(heights: &[f32], top: f32) -> (usize, f32) {
    let mut left = top;
    for (ix, height) in heights.iter().enumerate() {
        if left < *height {
            return (ix, left);
        }
        left -= height;
    }
    (heights.len(), 0.)
}

impl Source {
    fn metrics(&self) -> Option<Metrics> {
        match self {
            Self::Area(handle) => Metrics::new(
                handle.offset().y,
                handle.max_offset().height,
                handle.bounds().size.height,
            ),
            Self::List(list) => list.metrics(),
        }
    }

    fn scroll_to(&self, top: f32, max: f32) {
        let top = top.clamp(0., max);
        match self {
            Self::Area(handle) => handle.set_offset(point(handle.offset().x, px(-top))),
            Self::List(list) => list.scroll_to(top, max),
        }
    }
}

#[derive(Debug, Default)]
struct Hold {
    hover: bool,
    /// Where on the thumb it is held.
    grab: Option<f32>,
}

/// `content`, scrolling up and down with a bar at its right edge. Fills its parent.
#[derive(IntoElement)]
pub(crate) struct ScrollArea {
    id: ElementId,
    content: Stateful<Div>,
    theme: Theme,
}

pub(crate) fn scroll_area(
    id: impl Into<ElementId>,
    theme: &Theme,
    content: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
) -> ScrollArea {
    let id = id.into();
    ScrollArea {
        content: content(div().id(id.clone())),
        id,
        theme: *theme,
    }
}

impl RenderOnce for ScrollArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = ElementId::from((self.id, "scroll"));
        let handle = window.use_keyed_state(key, cx, |_, _| ScrollHandle::new());
        let handle = handle.read(cx).clone();
        div()
            .relative()
            .flex_1()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                self.content
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&handle),
            )
            .child(Bar {
                id: "bar".into(),
                source: Source::Area(handle),
                theme: self.theme,
            })
    }
}

/// The bar of a `uniform_list`; its parent is `relative()`.
pub(crate) fn rows_bar(list: &UniformListScrollHandle, theme: &Theme) -> impl IntoElement + use<> {
    Bar {
        id: "rows-bar".into(),
        source: Source::Area(list.0.borrow().base_handle.clone()),
        theme: *theme,
    }
}

/// The bar of a list that starts at its end, with about how high each row is; its parent is
/// `relative()`.
pub(crate) fn list_bar(
    list: &ListState,
    away_from_end: &Rc<Cell<bool>>,
    heights: Rc<[f32]>,
    theme: &Theme,
) -> impl IntoElement + use<> {
    Bar {
        id: "list-bar".into(),
        source: Source::List(EndList {
            list: list.clone(),
            away: away_from_end.clone(),
            heights,
        }),
        theme: *theme,
    }
}

#[derive(IntoElement)]
struct Bar {
    id: ElementId,
    source: Source,
    theme: Theme,
}

impl RenderOnce for Bar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let hold =
            window.use_keyed_state(self.id, cx, |_, _| Rc::new(RefCell::new(Hold::default())));
        let hold = hold.read(cx).clone();
        let (source, theme) = (self.source, self.theme);
        div()
            .absolute()
            .top_0()
            .right_0()
            .bottom_0()
            .w(px(BAR))
            .child(
                canvas(
                    |bounds, window, _| {
                        window.insert_hitbox(bounds, HitboxBehavior::BlockMouseExceptScroll)
                    },
                    move |bounds, hitbox, window, _| {
                        paint(bounds, &hitbox, source, &hold, theme.text, window);
                    },
                )
                .size_full(),
            )
    }
}

fn paint(
    bounds: Bounds<Pixels>,
    hitbox: &Hitbox,
    source: Source,
    hold: &Rc<RefCell<Hold>>,
    color: Hsla,
    window: &mut Window,
) {
    let Some(at) = source.metrics() else {
        *hold.borrow_mut() = Hold::default();
        return;
    };
    let track = f32::from(bounds.size.height);
    let (top, height) = at.thumb(track);
    let hot = {
        let hold = hold.borrow();
        hold.hover || hold.grab.is_some()
    };
    window.set_cursor_style(CursorStyle::Arrow, hitbox);
    let (width, alpha) = if hot { (8., 0.45) } else { (4., 0.22) };
    window.paint_quad(
        fill(
            Bounds::new(
                point(bounds.right() - px(width + 2.), bounds.top() + px(top + 2.)),
                size(px(width), px((height - 4.).max(1.))),
            ),
            color.opacity(alpha),
        )
        .corner_radii(px(width / 2.)),
    );

    let along = move |y: Pixels| f32::from(y - bounds.top());
    let (held, scrolled) = (hold.clone(), source.clone());
    let pressed_on = hitbox.clone();
    window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble
            || e.button != MouseButton::Left
            || !pressed_on.is_hovered(window)
        {
            return;
        }
        cx.stop_propagation();
        let y = along(e.position.y);
        if y >= top && y < top + height {
            held.borrow_mut().grab = Some(y - top);
        } else {
            let page = if y < top { -at.view } else { at.view } * 0.9;
            scrolled.scroll_to(at.top + page, at.max);
        }
        window.refresh();
    });
    let held = hold.clone();
    let over = hitbox.clone();
    window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble {
            return;
        }
        let grab = held.borrow().grab.filter(|_| e.dragging());
        if let Some(grab) = grab {
            source.scroll_to(at.at(along(e.position.y) - grab, track), at.max);
            cx.stop_propagation();
            window.refresh();
            return;
        }
        let now = Hold {
            hover: over.is_hovered(window),
            grab: None,
        };
        let mut held = held.borrow_mut();
        if held.hover != now.hover || held.grab.is_some() {
            *held = now;
            window.refresh();
        }
    });
    let held = hold.clone();
    window.on_mouse_event(move |e: &MouseUpEvent, phase, window, _| {
        if phase == DispatchPhase::Bubble
            && e.button == MouseButton::Left
            && held.borrow_mut().grab.take().is_some()
        {
            window.refresh();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_fits_has_no_bar() {
        assert_eq!(Metrics::new(px(0.), px(0.), px(500.)), None);
    }

    #[test]
    fn the_thumb_and_the_place_it_scrolls_to_agree() {
        let at = Metrics::new(px(-300.), px(1500.), px(500.)).unwrap();
        let (top, height) = at.thumb(500.);
        assert_eq!(height, 125.);
        assert_eq!(top, 75.);
        assert!((at.at(top, 500.) - 300.).abs() < 0.01);
        assert_eq!(at.at(-40., 500.), 0.);
        assert_eq!(at.at(9999., 500.), 1500.);
    }

    #[test]
    fn a_place_in_a_list_is_found_by_its_rows() {
        let rows = [100., 50., 200.];
        assert_eq!(row_at(&rows, 0.), (0, 0.));
        assert_eq!(row_at(&rows, 120.), (1, 20.));
        assert_eq!(row_at(&rows, 150.), (2, 0.));
        assert_eq!(row_at(&rows, 999.), (3, 0.));
    }

    #[test]
    fn a_long_list_keeps_a_thumb_to_hold() {
        let at = Metrics::new(px(-1e6), px(1e6), px(500.)).unwrap();
        assert_eq!(at.thumb(500.), (500. - MIN_THUMB, MIN_THUMB));
    }
}
