//! What reaches the user while another program is in front (ADR 0029): a notification when a
//! long reply is done, and a shortcut that brings the window up.

use std::io;
use std::num::NonZeroIsize;
use std::rc::Rc;
use std::time::Duration;

use futures::StreamExt;
use gpui::{
    AnyElement, AnyWindowHandle, Context, IntoElement, ParentElement, SharedString, Styled,
    Subscription, Window, div, px,
};
use platform::listener::{Event, Listener, Shortcut};
use store::GlobalShortcut;

use crate::shell::{Shell, hwnd, secondary, title};
use crate::text::tr;
use crate::widgets::{checkbox, segment, segments};

/// A reply that takes less is one the user is still waiting for.
const LONG_REPLY: Duration = Duration::from_secs(15);

/// How a reply ended that the user did not stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ended {
    Whole,
    Early,
}

pub(crate) struct Outside {
    window: AnyWindowHandle,
    hwnd: Option<NonZeroIsize>,
    /// Made when the first notification or shortcut needs it.
    listener: Option<Rc<Listener>>,
    /// The chat the notification on screen is about.
    told_of: Option<i64>,
    /// Why the shortcut does not work.
    shortcut_problem: Option<SharedString>,
    _activation: Subscription,
}

impl Outside {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self {
            window: window.window_handle(),
            hwnd: hwnd(window),
            listener: None,
            told_of: None,
            shortcut_problem: None,
            _activation: cx.observe_window_activation(window, |this, window, _| {
                if window.is_window_active()
                    && let Some(listener) = &this.outside.listener
                {
                    listener.clear_notification();
                }
            }),
        }
    }
}

/// The keys as they are printed on them, the same in every language.
fn written(shortcut: GlobalShortcut) -> &'static str {
    match shortcut {
        GlobalShortcut::Off => "",
        GlobalShortcut::CtrlAltSpace => "Ctrl+Alt+Space",
        GlobalShortcut::CtrlShiftSpace => "Ctrl+Shift+Space",
        GlobalShortcut::CtrlShiftF11 => "Ctrl+Shift+F11",
    }
}

fn keys(shortcut: GlobalShortcut) -> Option<Shortcut> {
    match shortcut {
        GlobalShortcut::Off => None,
        GlobalShortcut::CtrlAltSpace => Some(Shortcut::CTRL_ALT_SPACE),
        GlobalShortcut::CtrlShiftSpace => Some(Shortcut::CTRL_SHIFT_SPACE),
        GlobalShortcut::CtrlShiftF11 => Some(Shortcut::CTRL_SHIFT_F11),
    }
}

/// Whether to tell the user about a reply that took `took`.
fn worth_telling(on: bool, took: Duration, in_front: bool) -> bool {
    on && took >= LONG_REPLY && !in_front
}

/// The title and the text of a notification. Others may see the screen, so it says nothing
/// about the chat.
fn told(ended: Ended) -> (&'static str, &'static str) {
    let text = match ended {
        Ended::Whole => tr("The reply is ready."),
        Ended::Early => tr("The reply stopped before its end."),
    };
    ("Litebrisk LLM", text)
}

/// What to say when `shortcut` could not be had.
fn problem(shortcut: GlobalShortcut, asked: &io::Result<bool>) -> Option<SharedString> {
    let keys = written(shortcut);
    match asked {
        Ok(true) => None,
        Ok(false) => Some(
            tr!(
                "Another program uses {keys}. Choose other keys in Settings > General.",
                keys
            )
            .into(),
        ),
        Err(error) => Some(tr!("{keys} could not be turned on: {error}.", keys, error).into()),
    }
}

impl Shell {
    fn listener(&mut self, cx: &mut Context<Self>) -> io::Result<Rc<Listener>> {
        if let Some(listener) = &self.outside.listener {
            return Ok(listener.clone());
        }
        let (heard, mut events) = futures::channel::mpsc::unbounded();
        let listener = Rc::new(Listener::new(move |event| {
            // Fails only once the task below is gone, with the window.
            let _ = heard.unbounded_send(event);
        })?);
        cx.spawn(async move |this, cx| {
            while let Some(event) = events.next().await {
                let Ok((hwnd, handle)) =
                    this.update(cx, |this, _| (this.outside.hwnd, this.outside.window))
                else {
                    return;
                };
                // Not inside an update: Windows calls back into the window from here.
                if let Some(hwnd) = hwnd {
                    platform::window::bring_to_front(hwnd);
                }
                if event == Event::Notification {
                    let _ = handle.update(cx, |_, window, cx| {
                        this.update(cx, |this, cx| this.open_told_chat(window, cx))
                    });
                }
            }
        })
        .detach();
        self.outside.listener = Some(listener.clone());
        Ok(listener)
    }

    fn open_told_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(listener) = &self.outside.listener {
            listener.clear_notification();
        }
        if let Some(id) = self.outside.told_of.take()
            && !self.chat_removed(id)
        {
            self.open_chat_at(id, None, window, cx);
        }
    }

    /// A reply that took `took` ended by itself.
    pub(crate) fn reply_ended(
        &mut self,
        chat_id: Option<i64>,
        ended: Ended,
        took: Duration,
        cx: &mut Context<Self>,
    ) {
        let in_front = self.outside.hwnd.is_some_and(platform::window::is_in_front);
        if !worth_telling(self.settings.notify_replies, took, in_front) {
            return;
        }
        self.outside.told_of = chat_id;
        let (title, text) = told(ended);
        // The reply is in the chat all the same, so a notification Windows does not take is
        // dropped.
        let _ = self
            .listener(cx)
            .and_then(|listener| listener.notify(title, text));
    }

    fn ask_shortcut(
        &mut self,
        shortcut: GlobalShortcut,
        cx: &mut Context<Self>,
    ) -> io::Result<bool> {
        let keys = keys(shortcut);
        if keys.is_none() && self.outside.listener.is_none() {
            return Ok(true);
        }
        self.listener(cx)?.set_shortcut(keys)
    }

    /// The setting stays when the keys are taken: the other program may be gone next time.
    pub(crate) fn shortcut_at_start(&mut self, cx: &mut Context<Self>) {
        let shortcut = self.settings.global_shortcut;
        let asked = self.ask_shortcut(shortcut, cx);
        self.outside.shortcut_problem = problem(shortcut, &asked);
        if self.notice.is_none() {
            self.notice = self.outside.shortcut_problem.clone();
        }
    }

    fn choose_shortcut(&mut self, shortcut: GlobalShortcut, cx: &mut Context<Self>) {
        let asked = self.ask_shortcut(shortcut, cx);
        self.outside.shortcut_problem = problem(shortcut, &asked);
        if self.outside.shortcut_problem.is_none() {
            self.settings.global_shortcut = shortcut;
            self.save_settings(cx);
        }
        cx.notify();
    }

    /// The shortcut that works now, for the list of commands.
    pub(crate) fn shortcut_written(&self) -> Option<&'static str> {
        let shortcut = self.settings.global_shortcut;
        (shortcut != GlobalShortcut::Off).then(|| written(shortcut))
    }

    /// Settings > General.
    pub(crate) fn outside_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = &self.theme;
        let choice = |id: &'static str, value: GlobalShortcut, cx: &mut Context<Self>| {
            let label = match value {
                GlobalShortcut::Off => tr("Off"),
                keys => written(keys),
            };
            segment(
                id,
                label,
                self.settings.global_shortcut == value,
                t,
                cx.listener(move |this, _, _, cx| this.choose_shortcut(value, cx)),
            )
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(title(tr("While you work in other programs")))
            .child(div().pt(px(8.)).flex().child(checkbox(
                "notify-replies",
                tr("Notify me when a long reply is done"),
                self.settings.notify_replies,
                t,
                cx.listener(|this, _, _, cx| {
                    this.settings.notify_replies = !this.settings.notify_replies;
                    this.save_settings(cx);
                    cx.notify();
                }),
            )))
            .child(secondary(
                t,
                tr(
                    "For replies that take 15 seconds or more. The notification shows nothing of \
                     the chat.",
                ),
            ))
            .child(
                div()
                    .pt(px(8.))
                    .child(tr("Shortcut that brings this window up")),
            )
            .child(
                div().flex().child(
                    segments(t)
                        .child(choice("shortcut-off", GlobalShortcut::Off, cx))
                        .child(choice("shortcut-1", GlobalShortcut::CtrlAltSpace, cx))
                        .child(choice("shortcut-2", GlobalShortcut::CtrlShiftSpace, cx))
                        .child(choice("shortcut-3", GlobalShortcut::CtrlShiftF11, cx)),
                ),
            )
            .child(match &self.outside.shortcut_problem {
                Some(problem) => div().text_color(t.error).child(problem.clone()),
                None => secondary(
                    t,
                    tr("Works in every program while Litebrisk LLM is running."),
                ),
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_long_reply_in_the_background_is_told_and_only_when_asked_for() {
        let long = LONG_REPLY;
        assert!(worth_telling(true, long, false));
        assert!(!worth_telling(false, long, false));
        assert!(!worth_telling(true, long, true));
        assert!(!worth_telling(true, long - Duration::from_secs(1), false));
    }

    #[test]
    fn keys_that_are_taken_or_refused_are_named() {
        let shortcut = GlobalShortcut::CtrlAltSpace;
        assert_eq!(problem(shortcut, &Ok(true)), None);
        let taken = problem(shortcut, &Ok(false)).unwrap();
        assert!(taken.contains("Ctrl+Alt+Space"), "{taken}");
        let refused = problem(shortcut, &Err(io::Error::other("no window"))).unwrap();
        assert!(refused.contains("Ctrl+Alt+Space") && refused.contains("no window"));
    }
}
