//! The few controls the app is built from, sized like Litebrisk IDE's: 28 px controls, 13 px
//! text, 6 px corners. Each takes the theme it draws with.

use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{
    AnyElement, App, AppContext, BoxShadow, ClickEvent, Corner, Div, ElementId, FocusHandle,
    FontWeight, Hsla, InteractiveElement, IntoElement, MouseDownEvent, ParentElement, Pixels,
    Point, SharedString, Stateful, StatefulInteractiveElement, StyleRefinement, Styled, Window,
    anchored, deferred, div, hsla, point, prelude::FluentBuilder, px, relative, transparent_black,
};

use crate::icons::icon;
use crate::theme::Theme;

type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

pub(crate) const CONTROL_H: f32 = 28.;

static KEYBOARD: AtomicBool = AtomicBool::new(false);

/// Told of every key and mouse press: focus is shown to those who move it with the keyboard.
pub(crate) fn keyboard_in_use(yes: bool) {
    KEYBOARD.store(yes, Ordering::Relaxed);
}

/// The outline of the control that has the keyboard, for its `focus` style.
pub(crate) fn focus_ring(style: StyleRefinement, color: Hsla) -> StyleRefinement {
    if KEYBOARD.load(Ordering::Relaxed) {
        style.border_color(color)
    } else {
        style
    }
}

/// A focusable, clickable element: Enter and Space click it, a ring shows focus.
fn pressable(id: impl Into<ElementId>, theme: &Theme, on_click: OnClick) -> Stateful<Div> {
    let ring = theme.focus_ring;
    div()
        .id(id)
        .tab_index(0)
        .flex()
        .items_center()
        .rounded(px(6.))
        .border_1()
        .border_color(transparent_black())
        .focus(move |s| focus_ring(s, ring))
        .cursor_pointer()
        .on_click(on_click)
}

/// A row in the side panel or a settings section list, with an optional icon.
pub(crate) fn nav_item(
    id: impl Into<ElementId>,
    icon_name: Option<&'static str>,
    label: impl IntoElement,
    selected: bool,
    theme: &Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (hover, press) = (theme.hover, theme.press);
    let row = pressable(id, theme, Box::new(on_click))
        .w_full()
        .h(px(30.))
        .px(px(8.))
        .gap(px(10.))
        .text_size(px(13.))
        .when_some(icon_name, |d, name| {
            d.child(icon(name, 16., theme.text_muted))
        })
        .child(div().flex_1().min_w_0().overflow_hidden().child(label));
    if selected {
        row.bg(theme.selected)
    } else {
        row.hover(move |s| s.bg(hover)).active(move |s| s.bg(press))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ButtonKind {
    /// The one main action on a page.
    Primary,
    Secondary,
    /// A destructive action, after the user asked for it once.
    Danger,
}

pub(crate) fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    kind: ButtonKind,
    theme: &Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let ring = theme.focus_ring;
    let base = pressable(id, theme, Box::new(on_click))
        .h(px(CONTROL_H))
        .px(px(12.))
        .gap(px(6.))
        .flex_none()
        .justify_center()
        .text_size(px(13.))
        .child(label.into());
    match kind {
        ButtonKind::Primary | ButtonKind::Danger => {
            let fill = if kind == ButtonKind::Primary {
                theme.fill
            } else {
                theme.error
            };
            base.bg(fill)
                .border_color(fill)
                .text_color(theme.on_fill)
                .hover(move |s| s.bg(fill.opacity(0.88)))
                .active(move |s| s.bg(fill.opacity(0.76)))
                .focus(move |s| focus_ring(s, ring))
        }
        ButtonKind::Secondary => {
            let (hover, press) = (theme.hover, theme.press);
            base.border_color(theme.divider)
                .text_color(theme.text)
                .hover(move |s| s.bg(hover))
                .active(move |s| s.bg(press))
                .focus(move |s| focus_ring(s, ring))
        }
    }
}

/// A button that cannot be used now, in place of [`button`]: it takes no clicks and no
/// focus, and its tooltip says why.
pub(crate) fn unavailable(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    why: impl Into<SharedString>,
    theme: &Theme,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(CONTROL_H))
        .px(px(12.))
        .rounded(px(6.))
        .border_1()
        .border_color(theme.divider)
        .text_size(px(13.))
        .text_color(theme.text_muted.opacity(0.7))
        .tooltip(tooltip(why, *theme))
        .child(label.into())
}

/// A square button with only an icon; `label` names it for the tooltip.
pub(crate) fn icon_button(
    id: impl Into<ElementId>,
    icon_name: &'static str,
    label: &'static str,
    theme: &Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    unnamed_icon_button(id, icon_name, theme, on_click).tooltip(tooltip(label, *theme))
}

/// An [`icon_button`] without its tooltip, for while the menu it opened would be under it.
pub(crate) fn unnamed_icon_button(
    id: impl Into<ElementId>,
    icon_name: &'static str,
    theme: &Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (hover, press) = (theme.hover, theme.press);
    pressable(id, theme, Box::new(on_click))
        .size(px(CONTROL_H))
        .flex_none()
        .justify_center()
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(press))
        .child(icon(icon_name, 16., theme.text_muted))
}

/// A small, quiet text button, for actions next to content (Copy, Show details).
pub(crate) fn text_button(
    id: impl Into<ElementId>,
    icon_name: Option<&'static str>,
    label: impl IntoElement,
    theme: &Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (hover, press) = (theme.hover, theme.press);
    pressable(id, theme, Box::new(on_click))
        .h(px(24.))
        .px(px(6.))
        .gap(px(4.))
        .flex_none()
        .text_size(px(12.))
        .text_color(theme.text_muted)
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(press))
        .when_some(icon_name, |d, name| {
            d.child(icon(name, 14., theme.text_muted))
        })
        .child(label)
}

pub(crate) fn tooltip(
    label: impl Into<SharedString>,
    theme: Theme,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
    let label = label.into();
    move |_, cx| {
        let label = label.clone();
        cx.new(|_| Tooltip { label, theme }).into()
    }
}

struct Tooltip {
    label: SharedString,
    theme: Theme,
}

impl gpui::Render for Tooltip {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        floating(
            div()
                .px(px(8.))
                .py(px(4.))
                .text_size(px(12.))
                .bg(self.theme.panel)
                .border_1()
                .border_color(self.theme.divider)
                .text_color(self.theme.text)
                .child(self.label.clone()),
            &self.theme,
        )
    }
}

/// Popups and menus: 8 px corners and a soft two-layer shadow.
pub(crate) fn floating<E: Styled>(e: E, theme: &Theme) -> E {
    let a = if theme.is_dark { 1. } else { 0.5 };
    let layer = |alpha: f32, y: f32, blur: f32| BoxShadow {
        color: hsla(0., 0., 0., alpha * a),
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(0.),
    };
    e.rounded(px(8.))
        .shadow(vec![layer(0.32, 12., 32.), layer(0.22, 2., 6.)])
}

/// Where a popover opens from the control that opened it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Opens {
    /// Above, left edges in line: for controls near the bottom of the window.
    Up,
    /// Below, right edges in line: for controls in a header.
    DownLeftward,
}

/// A popover for the control it is placed next to, whose parent must be `relative()`. It
/// is drawn above everything else, kept inside the window, and a press anywhere outside
/// it calls `dismiss` with the press. Whoever opens it gives `focus` the keyboard, and the arrow
/// keys then move between the controls in it.
pub(crate) fn popover(
    opens: Opens,
    focus: &FocusHandle,
    content: impl IntoElement,
    dismiss: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let (pin, corner) = match opens {
        Opens::Up => (div().absolute().top_0().left_0(), Corner::BottomLeft),
        Opens::DownLeftward => (div().absolute().bottom_0().right_0(), Corner::TopRight),
    };
    let held = match opens {
        Opens::Up => div().mb(px(6.)),
        Opens::DownLeftward => div().mt(px(6.)),
    };
    pin.child(
        deferred(
            anchored()
                .anchor(corner)
                .snap_to_window_with_margin(px(8.))
                .child(dismissable(held, focus, content, dismiss)),
        )
        .with_priority(1),
    )
}

/// A menu at `at`, where the right mouse button was pressed. It behaves like a [`popover`].
pub(crate) fn context_menu(
    at: Point<Pixels>,
    focus: &FocusHandle,
    content: impl IntoElement,
    dismiss: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    deferred(
        anchored()
            .position(at)
            .snap_to_window_with_margin(px(8.))
            .child(dismissable(div(), focus, content, dismiss)),
    )
    .with_priority(1)
}

/// `content` in `holder`, with the arrow keys moving between its controls until a press
/// outside dismisses it.
fn dismissable(
    holder: Div,
    focus: &FocusHandle,
    content: impl IntoElement,
    dismiss: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let focus = focus.clone();
    let holder = holder
        .occlude()
        .track_focus(&focus)
        .on_key_down(move |event, window, cx| {
            let before = window.focused(cx);
            match event.keystroke.key.as_str() {
                "down" | "right" => window.focus_next(),
                "up" | "left" => window.focus_prev(),
                _ => return,
            }
            cx.stop_propagation();
            // At either end the focus stays where it was.
            if let Some(before) = before
                && !focus.contains_focused(window, cx)
            {
                window.focus(&before);
            }
        })
        .on_mouse_down_out(dismiss)
        .child(content);
    crate::motion::menu_in(holder)
}

/// A thin line filled to `percent`, under text that says the same.
pub(crate) fn progress_line(theme: &Theme, percent: u8) -> Div {
    div()
        .mt(px(6.))
        .w(px(200.))
        .h(px(4.))
        .rounded(px(2.))
        .bg(theme.divider)
        .child(
            div()
                .h_full()
                .w(relative(f32::from(percent.min(100)) / 100.))
                .rounded(px(2.))
                .bg(theme.fill),
        )
}

/// A row of [`segment`]s.
pub(crate) fn segments(theme: &Theme) -> Div {
    div()
        .max_w_full()
        .flex()
        .flex_wrap()
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(8.))
        .border_1()
        .border_color(theme.divider)
}

/// A menu: a floating panel of `items`.
pub(crate) fn menu(theme: &Theme, width: f32, items: Vec<AnyElement>) -> Div {
    floating(
        div()
            .w(px(width))
            .p(px(4.))
            .flex()
            .flex_col()
            .gap(px(1.))
            .bg(theme.panel)
            .border_1()
            .border_color(theme.divider)
            .children(items),
        theme,
    )
}

/// A row in a menu.
pub(crate) fn menu_item(
    id: impl Into<ElementId>,
    icon_name: Option<&'static str>,
    label: impl IntoElement,
    theme: &Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (hover, press) = (theme.hover, theme.press);
    pressable(id, theme, Box::new(on_click))
        .min_h(px(30.))
        .px(px(8.))
        .gap(px(8.))
        .text_size(px(13.))
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(press))
        .when_some(icon_name, |d, name| {
            d.child(icon(name, 16., theme.text_muted))
        })
        .child(div().flex_1().min_w_0().child(label))
}

/// A section heading inside a panel: small, muted, semibold.
pub(crate) fn heading(theme: &Theme, text: impl Into<SharedString>) -> Div {
    div()
        .pt(px(12.))
        .pb(px(4.))
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.text_muted)
        .child(text.into())
}

/// An on/off choice. The box shows a check mark when on, so the state does not rest on color.
pub(crate) fn checkbox(
    id: impl Into<ElementId>,
    label: &'static str,
    checked: bool,
    theme: &Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (hover, press) = (theme.hover, theme.press);
    let mark = div()
        .size(px(16.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .border_1();
    let mark = if checked {
        mark.bg(theme.fill)
            .border_color(theme.fill)
            .child(icon("check", 12., theme.on_fill))
    } else {
        mark.border_color(theme.text_muted)
    };
    pressable(id, theme, Box::new(on_click))
        .h(px(CONTROL_H))
        .px(px(6.))
        // The box lines up with the text around it; the padding is for the hover fill.
        .ml(px(-7.))
        .gap(px(8.))
        .text_size(px(13.))
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(press))
        .child(mark)
        .child(label)
}

/// One choice of a few, shown side by side; the chosen one is marked by fill and by a check
/// mark, so the state does not rest on color alone.
pub(crate) fn segment(
    id: impl Into<ElementId>,
    label: &str,
    chosen: bool,
    theme: &Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (hover, press) = (theme.hover, theme.press);
    let item = pressable(id, theme, Box::new(on_click))
        .h(px(26.))
        .px(px(12.))
        .gap(px(6.))
        .text_size(px(13.))
        .child(SharedString::from(label.to_owned()));
    if chosen {
        item.bg(theme.selected)
            .child(icon("check", 14., theme.text))
    } else {
        item.hover(move |s| s.bg(hover))
            .active(move |s| s.bg(press))
    }
}

/// An on/off filter: a pill, with a check mark when on.
pub(crate) fn chip(
    id: impl Into<ElementId>,
    label: &'static str,
    on: bool,
    theme: &Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (hover, press, ring) = (theme.hover, theme.press, theme.focus_ring);
    let pill = pressable(id, theme, Box::new(on_click))
        .h(px(26.))
        .px(px(10.))
        .gap(px(6.))
        .flex_none()
        .rounded(px(13.))
        .border_color(theme.divider)
        .text_size(px(12.))
        .focus(move |s| focus_ring(s, ring))
        .when(on, |d| d.child(icon("check", 12., theme.text)))
        .child(label);
    if on {
        pill.bg(theme.selected)
    } else {
        pill.hover(move |s| s.bg(hover))
            .active(move |s| s.bg(press))
    }
}
