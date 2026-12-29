//! What reaches the user while another program is in front (ADR 0029): a notification when a
//! long reply is done.

use std::io;
use std::num::NonZeroIsize;
use std::rc::Rc;
use std::time::Duration;

use futures::StreamExt;
use gpui::{
    AnyElement, AnyWindowHandle, Context, IntoElement, ParentElement, Styled, Subscription, Window,
    div, px,
};
use platform::listener::{Event, Listener};

use crate::shell::{Shell, hwnd, secondary, title};
use crate::text::tr;
use crate::widgets::checkbox;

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
    /// Made when the first notification needs it.
    listener: Option<Rc<Listener>>,
    /// The chat the notification on screen is about.
    told_of: Option<i64>,
    _activation: Subscription,
}

impl Outside {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self {
            window: window.window_handle(),
            hwnd: hwnd(window),
            listener: None,
            told_of: None,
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

    /// Settings > General.
    pub(crate) fn outside_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = &self.theme;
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
}
