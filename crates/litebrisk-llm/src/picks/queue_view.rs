//! The download queue in the status bar, and the list of it that opens from there.

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseDownEvent, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use super::Wanted;
use super::queue::{State, percent};
use crate::format;
use crate::shell::{Popup, Shell};
use crate::text::{count, tr};
use crate::widgets::{Opens, floating, heading, icon_button, popover, progress_line, text_button};

impl Shell {
    /// What the queue is doing, for the status bar; a click lists it.
    pub(crate) fn download_status(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (waiting, stopped) = (self.fetch.waiting(), self.fetch.paused_or_failed());
        let line = match &self.fetch.active {
            Some(active) => {
                let now = tr!(
                    "Downloading {name}: {percent}%",
                    name = active.wanted.name(),
                    percent = percent(active.progress)
                );
                if waiting > 0 {
                    let more = count!(waiting, "1 more waiting", "{n} more waiting");
                    format!("{now} \u{b7} {more}")
                } else {
                    now
                }
            }
            None if stopped > 0 && !self.moving.running() => {
                count!(stopped, "1 download stopped", "{n} downloads stopped")
            }
            None => return None,
        };
        let open = self.fetch.listed;
        Some(
            div()
                .relative()
                .child(text_button(
                    "download-queue",
                    None,
                    SharedString::from(line),
                    &self.theme,
                    cx.listener(|this, e, window, cx| {
                        if !this.closed_by(Popup::Downloads, e) && !this.close_queue(cx) {
                            this.open_queue(window, cx);
                        }
                    }),
                ))
                .when(open, |d| {
                    d.child(popover(
                        Opens::Up,
                        &self.menu_focus,
                        self.queue_list(cx),
                        cx.listener(|this, e: &MouseDownEvent, window, cx| {
                            this.dismissed_by = Some((Popup::Downloads, e.position));
                            this.close_queue(cx);
                            window.focus(this.window_focus());
                        }),
                    ))
                })
                .into_any_element(),
        )
    }

    pub(crate) fn queue_shown(&self) -> bool {
        self.downloading() || self.fetch.paused_or_failed() > 0
    }

    pub(crate) fn open_queue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fetch.listed = true;
        window.focus(&self.menu_focus);
        cx.notify();
    }

    /// Closes the list of the queue. Returns whether it was open.
    pub(crate) fn close_queue(&mut self, cx: &mut Context<Self>) -> bool {
        let open = std::mem::take(&mut self.fetch.listed);
        if open {
            self.chats.focus_composer = true;
            cx.notify();
        }
        open
    }

    fn queue_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = self.theme;
        let going = self.fetch.going().count();
        let stopped = self.fetch.paused_or_failed();
        // The buttons for all of them are there only when they save presses.
        let all = if going > 1 {
            Some(text_button(
                "queue-pause-all",
                None,
                tr("Pause all"),
                &t,
                cx.listener(|this, _, _, cx| this.pause_all(cx)),
            ))
        } else if going == 0 && stopped > 1 {
            Some(text_button(
                "queue-resume-all",
                None,
                tr("Resume all"),
                &t,
                cx.listener(|this, _, _, cx| this.resume_all(cx)),
            ))
        } else {
            None
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        if let Some(active) = &self.fetch.active {
            rows.push(self.queue_row(&active.wanted, None, 0, cx));
        }
        for (ix, item) in self.fetch.items.iter().enumerate() {
            if item.state != State::Removing {
                rows.push(self.queue_row(&item.wanted, Some(&item.state), ix as u64 + 1, cx));
            }
        }
        floating(
            div()
                .w(px(380.))
                .p(px(12.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .bg(t.panel)
                .border_1()
                .border_color(t.divider)
                .text_size(px(13.))
                .text_color(t.text)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(heading(&t, tr("Downloads")).pt_0().pb_0())
                        .children(all),
                )
                .child(
                    div()
                        .id("queue-rows")
                        .max_h(px(360.))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .children(rows),
                ),
            &t,
        )
    }

    /// A model in the list of the queue; `state` is `None` for the one being fetched.
    fn queue_row(
        &self,
        wanted: &Wanted,
        state: Option<&State>,
        key: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.theme;
        let have = self.arrived_of(wanted);
        let amount = |done: u64| {
            tr!(
                "{done} of {total}",
                done = format::bytes(done),
                total = format::bytes(wanted.size())
            )
        };
        let active = self.fetch.active.as_ref().filter(|_| state.is_none());
        let adding = active.is_some_and(|a| a.adding);
        let line: SharedString = match state {
            None if adding => tr("Checking the file\u{2026}").into(),
            None => amount(active.map_or(0, |a| a.progress.done)).into(),
            Some(State::Waiting) => self.queue_place(wanted),
            Some(State::Paused) => tr!("Paused, {amount}", amount = amount(have)).into(),
            Some(State::Failed(why)) => why.clone(),
            Some(State::Removing) => SharedString::default(),
        };
        let failed = matches!(state, Some(State::Failed(_)));
        let going = matches!(state, None | Some(State::Waiting));
        let (toggle, remove) = (wanted.clone(), wanted.clone());
        let buttons = (!adding).then(|| {
            let toggle = if going {
                text_button(
                    ("queue-pause", key),
                    None,
                    tr("Pause"),
                    &t,
                    cx.listener(move |this, _, _, cx| this.pause_download(&toggle, cx)),
                )
            } else {
                text_button(
                    ("queue-resume", key),
                    None,
                    tr("Resume"),
                    &t,
                    cx.listener(move |this, _, _, cx| this.start_download(toggle.clone(), cx)),
                )
            };
            let discard = cx.listener(move |this: &mut Shell, _: &gpui::ClickEvent, _, cx| {
                this.discard(remove.clone(), cx);
            });
            // Losing what arrived is said before the press.
            let out = if have > 0 || state.is_none() {
                icon_button(
                    ("queue-discard", key),
                    "trash-2",
                    tr("Take out of the queue and delete what arrived"),
                    &t,
                    discard,
                )
            } else {
                icon_button(
                    ("queue-remove", key),
                    "x",
                    tr("Take out of the queue"),
                    &t,
                    discard,
                )
            };
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(2.))
                .child(toggle)
                .child(out)
        });
        div()
            .flex()
            .items_start()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(SharedString::from(wanted.name().to_owned())),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(if failed { t.error } else { t.text_muted })
                            .child(line),
                    )
                    .children(active.map(|a| progress_line(&t, percent(a.progress)))),
            )
            .children(buttons)
            .into_any_element()
    }
}
