//! Projects: chats kept together under a name, with instructions sent before each chat's
//! own and the model new chats in them start on (docs/adr/0006-database.md, schema 10).

use std::collections::HashSet;

use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, IntoElement, ParentElement, SharedString,
    Styled, Subscription, Window, div, prelude::FluentBuilder, px,
};
use store::{Chat, Project};

use crate::scrollbar::scroll_area;
use crate::shell::{Shell, secondary};
use crate::text::{count, tr};
use crate::text_area::{Submitted, TextArea};
use crate::theme::Theme;
use crate::widgets::{
    ButtonKind, Opens, button, icon_button, menu, menu_item, popover, text_button,
};

/// The width of the project page's column, as the conversation's.
const COLUMN: f32 = 720.;
/// Projects offered by name in a chat's menu; past this, the project page moves chats.
const MENU_PROJECTS: usize = 8;

pub(crate) struct Projects {
    list: Vec<Project>,
    /// The project whose page is shown in place of a chat.
    open: Option<i64>,
    /// Projects whose chats the side panel lists under them.
    expanded: HashSet<i64>,
    renaming: Option<(Entity<TextArea>, Subscription)>,
    /// The open project's instructions, as edited.
    instructions: Entity<TextArea>,
    model_menu: bool,
    confirm_delete: bool,
    problem: Option<SharedString>,
    _save: Subscription,
}

impl Projects {
    pub(crate) fn new(theme: Theme, cx: &mut Context<Shell>) -> Self {
        let instructions = cx.new(|cx| {
            TextArea::new(
                "For example: You review contracts for a small shop. Answer in Ukrainian.".into(),
                theme,
                cx,
            )
        });
        let save = cx.subscribe(&instructions, |this, _, _: &Submitted, cx| {
            this.save_project_instructions(cx);
        });
        Self {
            list: Vec::new(),
            open: None,
            expanded: HashSet::new(),
            renaming: None,
            instructions,
            model_menu: false,
            confirm_delete: false,
            problem: None,
            _save: save,
        }
    }

    pub(crate) fn set_theme(&self, theme: Theme, cx: &mut Context<Shell>) {
        self.instructions
            .update(cx, |area, cx| area.set_theme(theme, cx));
        if let Some((field, _)) = &self.renaming {
            field.update(cx, |area, cx| area.set_theme(theme, cx));
        }
    }
}

/// A row of the side panel's chat list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SideRow {
    Project(i64),
    /// A chat, and whether it is listed under its project.
    Chat(i64, bool),
    /// When the chats below it were last used.
    When(Age),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Age {
    Today,
    Yesterday,
    Week,
    Month,
    Older,
}

impl Age {
    /// `midnight` is when today began here; both in seconds since 1970.
    fn of(used: i64, midnight: i64) -> Self {
        const DAY: i64 = 86_400;
        match midnight - used {
            i64::MIN..=0 => Self::Today,
            1..=DAY => Self::Yesterday,
            86_401..=604_800 => Self::Week,
            604_801..=2_592_000 => Self::Month,
            _ => Self::Older,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Today => tr("Today"),
            Self::Yesterday => tr("Yesterday"),
            Self::Week => tr("Last 7 days"),
            Self::Month => tr("Last 30 days"),
            Self::Older => tr("Older"),
        }
    }
}

/// The side panel's rows: the pinned chats, each project with its chats when it is open, then
/// the chats in no project, under the days they were last used. A chat whose project is gone is listed with the others.
fn side_rows(
    projects: &[Project],
    expanded: &HashSet<i64>,
    chats: &[Chat],
    midnight: i64,
) -> Vec<SideRow> {
    let mut rows = Vec::with_capacity(projects.len() + chats.len());
    rows.extend(
        chats
            .iter()
            .filter(|c| c.pinned)
            .map(|c| SideRow::Chat(c.id, false)),
    );
    for project in projects {
        rows.push(SideRow::Project(project.id));
        if expanded.contains(&project.id) {
            rows.extend(
                chats
                    .iter()
                    .filter(|c| !c.pinned && c.project_id == Some(project.id))
                    .map(|c| SideRow::Chat(c.id, true)),
            );
        }
    }
    let known: HashSet<i64> = projects.iter().map(|p| p.id).collect();
    let mut group = None;
    for chat in chats
        .iter()
        .filter(|c| !c.pinned && c.project_id.is_none_or(|p| !known.contains(&p)))
    {
        let age = Age::of(chat.updated_at, midnight);
        if group.replace(age) != Some(age) {
            rows.push(SideRow::When(age));
        }
        rows.push(SideRow::Chat(chat.id, false));
    }
    rows
}

/// What the model is told before a chat in `project`: the project's instructions, then the
/// chat's own.
pub(crate) fn combined_instructions(project: Option<&str>, chat: Option<&str>) -> Option<String> {
    match (project, chat) {
        (Some(p), Some(c)) => Some(format!("{p}\n\n{c}")),
        (Some(one), None) | (None, Some(one)) => Some(one.to_owned()),
        (None, None) => None,
    }
}

impl Shell {
    pub(crate) fn load_projects(&mut self, cx: &mut Context<Self>) {
        let projects = self.db.projects();
        cx.spawn(async move |this, cx| {
            let result = projects.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(list) => this.projects.list = list,
                    Err(error) => {
                        this.projects.problem =
                            Some(tr!("The projects could not be read: {error}.", error).into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The database forgot the removed model `model` for its projects; so does the list.
    pub(crate) fn project_model_removed(&mut self, model: i64) {
        for project in &mut self.projects.list {
            if project.model_id == Some(model) {
                project.model_id = None;
            }
        }
    }

    pub(crate) fn projects_listed(&self) -> &[Project] {
        &self.projects.list
    }

    pub(crate) fn project(&self, id: i64) -> Option<&Project> {
        self.projects.list.iter().find(|p| p.id == id)
    }

    pub(crate) fn side_rows(&self) -> Vec<SideRow> {
        side_rows(
            &self.projects.list,
            &self.projects.expanded,
            self.chats_listed(),
            crate::format::now() - i64::from(platform::system::seconds_since_midnight()),
        )
    }

    pub(crate) fn open_project_id(&self) -> Option<i64> {
        self.projects.open
    }

    /// Leaves the project page, for a chat.
    pub(crate) fn close_project_page(&mut self) {
        self.projects.open = None;
        self.projects.renaming = None;
        self.projects.model_menu = false;
        self.projects.confirm_delete = false;
    }

    /// The project page for `id`, and its chats in the side panel.
    pub(crate) fn open_project(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project(id) else {
            return;
        };
        let text = project.instructions.clone().unwrap_or_default();
        if self.projects.open == Some(id) {
            // A second press folds its chats away again.
            if !self.projects.expanded.remove(&id) {
                self.projects.expanded.insert(id);
            }
            cx.notify();
            return;
        }
        self.leave_for_project(cx);
        self.close_project_page();
        self.projects.open = Some(id);
        self.projects.expanded.insert(id);
        self.projects
            .instructions
            .update(cx, |area, cx| area.set_text(&text, cx));
        self.show_chats(cx);
        window.focus(self.projects.instructions.read(cx).focus_handle());
        cx.notify();
    }

    pub(crate) fn new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let created = self.db.create_project(tr("New project"), None);
        let window_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let result = created.await;
            let _ = cx.update_window(window_handle, |_, window, cx| {
                let _ = this.update(cx, |this, cx| match result {
                    Ok(project) => {
                        let id = project.id;
                        this.projects.list.push(project);
                        sort(&mut this.projects.list);
                        this.open_project(id, window, cx);
                        this.start_project_rename(window, cx);
                    }
                    Err(error) => {
                        this.projects.problem =
                            Some(tr!("The project could not be created: {error}.", error).into());
                        cx.notify();
                    }
                });
            });
        })
        .detach();
    }

    pub(crate) fn start_project_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.projects.open.and_then(|id| self.project(id)) else {
            return;
        };
        let name = project.name.clone();
        let theme = self.theme;
        let field = cx.new(|cx| {
            let mut field = TextArea::new("Project name".into(), theme, cx);
            field.set_text(&name, cx);
            field.select_everything(cx);
            field
        });
        let enter = cx.subscribe(&field, |this, _, _: &Submitted, cx| {
            this.finish_project_rename(cx);
        });
        window.focus(field.read(cx).focus_handle());
        self.projects.renaming = Some((field, enter));
        cx.notify();
    }

    fn finish_project_rename(&mut self, cx: &mut Context<Self>) {
        let (Some(id), Some((field, _))) = (self.projects.open, self.projects.renaming.take())
        else {
            return;
        };
        let saved = self.db.rename_project(id, field.read(cx).text());
        cx.spawn(async move |this, cx| {
            let result = saved.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(name) => {
                        if let Some(p) = this.projects.list.iter_mut().find(|p| p.id == id) {
                            p.name = name;
                        }
                        sort(&mut this.projects.list);
                    }
                    Err(error) => {
                        this.projects.problem =
                            Some(tr!("The project could not be renamed: {error}.", error).into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn save_project_instructions(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.projects.open else {
            return;
        };
        let text = self.projects.instructions.read(cx).text().to_owned();
        let saved = self.db.set_project_instructions(id, &text);
        cx.spawn(async move |this, cx| {
            let result = saved.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(kept) => {
                        if let Some(p) = this.projects.list.iter_mut().find(|p| p.id == id) {
                            p.instructions = kept;
                        }
                        this.projects.problem = None;
                    }
                    Err(error) => {
                        this.projects.problem = Some(
                            tr!("The instructions could not be saved: {error}.", error).into(),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Returns whether the menu was open.
    pub(crate) fn close_project_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !std::mem::take(&mut self.projects.model_menu) {
            return false;
        }
        window.focus(self.projects.instructions.read(cx).focus_handle());
        cx.notify();
        true
    }

    fn set_project_model(&mut self, id: i64, model: Option<i64>, cx: &mut Context<Self>) {
        self.projects.model_menu = false;
        if let Some(p) = self.projects.list.iter_mut().find(|p| p.id == id) {
            p.model_id = model;
        }
        let saved = self.db.set_project_model(id, model);
        cx.spawn(async move |this, cx| {
            if let Err(error) = saved.await {
                let _ = this.update(cx, |this, cx| {
                    this.projects.problem =
                        Some(tr!("The model could not be saved: {error}.", error).into());
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn delete_project(&mut self, id: i64, cx: &mut Context<Self>) {
        let deleted = self.db.delete_project(id);
        cx.spawn(async move |this, cx| {
            let result = deleted.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        this.projects.list.retain(|p| p.id != id);
                        this.projects.expanded.remove(&id);
                        if this.projects.open == Some(id) {
                            this.close_project_page();
                        }
                        this.chats_left_project(id);
                    }
                    Err(error) => {
                        this.projects.problem =
                            Some(tr!("The project could not be deleted: {error}.", error).into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn move_chats(&mut self, chats: &[i64], project: Option<i64>, cx: &mut Context<Self>) {
        for chat in chats {
            self.move_chat(*chat, project, cx);
        }
    }

    /// Puts chat `chat_id` in project `project`, or takes it out with `None`.
    fn move_chat(&mut self, chat_id: i64, project: Option<i64>, cx: &mut Context<Self>) {
        self.set_listed_chat_project(chat_id, project);
        if let Some(project) = project {
            self.projects.expanded.insert(project);
        }
        let saved = self.db.set_chat_project(chat_id, project);
        cx.spawn(async move |this, cx| {
            if let Err(error) = saved.await {
                let _ = this.update(cx, |this, cx| {
                    this.projects.problem =
                        Some(tr!("The chat could not be moved: {error}.", error).into());
                    // The list on screen goes back to what the database holds.
                    this.load_chats(cx);
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// Moves `chats` into a new project, and opens the project to name it.
    fn move_chats_to_new_project(
        &mut self,
        chats: Vec<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let model = self
            .chats_listed()
            .iter()
            .find(|c| chats.contains(&c.id))
            .and_then(|c| c.model_id);
        let created = self.db.create_project(tr("New project"), model);
        let window_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let result = created.await;
            let _ = cx.update_window(window_handle, |_, window, cx| {
                let _ = this.update(cx, |this, cx| match result {
                    Ok(project) => {
                        let id = project.id;
                        this.projects.list.push(project);
                        sort(&mut this.projects.list);
                        this.move_chats(&chats, Some(id), cx);
                        this.open_project(id, window, cx);
                        this.start_project_rename(window, cx);
                    }
                    Err(error) => {
                        this.projects.problem =
                            Some(tr!("The project could not be created: {error}.", error).into());
                        cx.notify();
                    }
                });
            });
        })
        .detach();
    }

    /// The menu items that move `chats` between projects.
    pub(crate) fn move_items(&self, chats: &[i64], cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = self.theme;
        // The projects they are in, each once.
        let mut held: Vec<Option<i64>> = self
            .chats_listed()
            .iter()
            .filter(|c| chats.contains(&c.id))
            .map(|c| c.project_id.filter(|id| self.project(*id).is_some()))
            .collect();
        held.sort_unstable();
        held.dedup();
        let mut items: Vec<AnyElement> = self
            .projects
            .list
            .iter()
            .filter(|p| held != [Some(p.id)])
            .take(MENU_PROJECTS)
            .map(|p| {
                let (to, ids) = (p.id, chats.to_vec());
                menu_item(
                    ("chat-move", to as u64),
                    Some("folder"),
                    tr!("Move to {name}", name = p.name),
                    &t,
                    cx.listener(move |this, _, _, cx| {
                        this.close_chat_menu(cx);
                        this.move_chats(&ids, Some(to), cx);
                    }),
                )
                .into_any_element()
            })
            .collect();
        let ids = chats.to_vec();
        items.push(
            menu_item(
                "chat-move-new",
                Some("plus"),
                tr("Move to a new project"),
                &t,
                cx.listener(move |this, _, window, cx| {
                    this.close_chat_menu(cx);
                    this.move_chats_to_new_project(ids.clone(), window, cx);
                }),
            )
            .into_any_element(),
        );
        let out: Option<SharedString> = match held.as_slice() {
            [None] | [] => None,
            [Some(id)] => self
                .project(*id)
                .map(|p| tr!("Remove from {name}", name = p.name).into()),
            _ => Some(tr("Remove from projects").into()),
        };
        if let Some(label) = out {
            let ids = chats.to_vec();
            items.push(
                menu_item(
                    "chat-move-out",
                    Some("x"),
                    label,
                    &t,
                    cx.listener(move |this, _, _, cx| {
                        this.close_chat_menu(cx);
                        this.move_chats(&ids, None, cx);
                    }),
                )
                .into_any_element(),
            );
        }
        items
    }

    /// A project's row in the side panel.
    pub(crate) fn project_row(&self, id: i64, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.theme;
        let project = self.project(id)?;
        let open = self.projects.expanded.contains(&id);
        let selected = self.showing_chats() && self.projects.open == Some(id);
        Some(
            crate::widgets::nav_item(
                ("project", id as u64),
                Some(if open {
                    "chevron-down"
                } else {
                    "chevron-right"
                }),
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(crate::icons::icon("folder", 14., t.text_muted))
                    .child(
                        div()
                            .min_w_0()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .overflow_hidden()
                            .child(SharedString::from(project.name.clone())),
                    ),
                selected,
                &t,
                cx.listener(move |this, _, window, cx| this.open_project(id, window, cx)),
            )
            .into_any_element(),
        )
    }

    /// The project page, shown in place of a chat.
    pub(crate) fn project_page(&self, id: i64, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let Some(project) = self.project(id) else {
            return div().into_any_element();
        };
        let chats: Vec<&Chat> = self
            .chats_listed()
            .iter()
            .filter(|c| c.project_id == Some(id))
            .collect();

        let title: AnyElement = match &self.projects.renaming {
            Some((field, _)) => div()
                .flex()
                .flex_col()
                .flex_1()
                .px(px(8.))
                .py(px(4.))
                .rounded(px(6.))
                .border_1()
                .border_color(t.focus_ring)
                .bg(t.bg)
                .child(field.clone())
                .into_any_element(),
            None => div()
                .flex()
                .items_center()
                .gap(px(4.))
                .min_w_0()
                .child(
                    div()
                        .text_size(px(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(SharedString::from(project.name.clone())),
                )
                .child(icon_button(
                    "project-rename",
                    "pencil",
                    tr("Rename project"),
                    &t,
                    cx.listener(|this, _, window, cx| this.start_project_rename(window, cx)),
                ))
                .into_any_element(),
        };

        let model_name = project
            .model_id
            .and_then(|m| self.usable_models().find(|x| x.id == m))
            .map_or_else(
                || tr("The one the last chat used").to_owned(),
                |m| m.display_name().to_owned(),
            );
        let mut model_items: Vec<AnyElement> = vec![
            menu_item(
                "project-model-last",
                Some(if project.model_id.is_none() {
                    "check"
                } else {
                    "box"
                }),
                tr("The one the last chat used"),
                &t,
                cx.listener(move |this, _, _, cx| this.set_project_model(id, None, cx)),
            )
            .into_any_element(),
        ];
        for model in self.usable_models() {
            let model_id = model.id;
            model_items.push(
                menu_item(
                    ("project-model", model_id as u64),
                    Some(if project.model_id == Some(model_id) {
                        "check"
                    } else {
                        "box"
                    }),
                    model.display_name().to_owned(),
                    &t,
                    cx.listener(move |this, _, _, cx| {
                        this.set_project_model(id, Some(model_id), cx);
                    }),
                )
                .into_any_element(),
            );
        }
        let model_picker = div()
            .relative()
            .flex()
            .child(text_button(
                "project-model",
                Some("chevron-down"),
                model_name,
                &t,
                cx.listener(|this, _, window, cx| {
                    this.projects.model_menu = !this.projects.model_menu;
                    window.focus(&this.menu_focus);
                    cx.notify();
                }),
            ))
            .when(self.projects.model_menu, |d| {
                d.child(popover(
                    Opens::Up,
                    &self.menu_focus,
                    menu(&t, 280., model_items),
                    cx.listener(|this, _, _, cx| {
                        this.projects.model_menu = false;
                        cx.notify();
                    }),
                ))
            });

        let chat_rows = chats.iter().map(|chat| {
            let chat_id = chat.id;
            crate::widgets::nav_item(
                ("project-chat", chat_id as u64),
                Some("message-square"),
                div()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .overflow_hidden()
                    .child(SharedString::from(chat.title.clone())),
                false,
                &t,
                cx.listener(move |this, _, window, cx| {
                    this.open_chat_from_project(chat_id, window, cx)
                }),
            )
        });

        let delete: AnyElement = if self.projects.confirm_delete {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(secondary(
                    &t,
                    match chats.len() {
                        0 => tr("Delete this project?").to_owned(),
                        n => count!(
                            n,
                            "Delete this project? Its chat stays, outside any project.",
                            "Delete this project? Its {n} chats stay, outside any project."
                        ),
                    },
                ))
                .child(button(
                    "project-delete-confirm",
                    tr("Delete"),
                    ButtonKind::Danger,
                    &t,
                    cx.listener(move |this, _, _, cx| this.delete_project(id, cx)),
                ))
                .child(button(
                    "project-delete-keep",
                    tr("Keep"),
                    ButtonKind::Secondary,
                    &t,
                    cx.listener(|this, _, _, cx| {
                        this.projects.confirm_delete = false;
                        cx.notify();
                    }),
                ))
                .into_any_element()
        } else {
            div()
                .flex()
                .child(text_button(
                    "project-delete",
                    Some("trash-2"),
                    tr("Delete project"),
                    &t,
                    cx.listener(|this, _, _, cx| {
                        this.projects.confirm_delete = true;
                        cx.notify();
                    }),
                ))
                .into_any_element()
        };

        let section = |label: &'static str| {
            div()
                .pt(px(8.))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text_muted)
                .child(label)
        };
        let column = div()
            .w(px(COLUMN))
            .max_w_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(div().flex_1().min_w_0().child(title))
                    .child(button(
                        "project-new-chat",
                        tr("New chat"),
                        ButtonKind::Primary,
                        &t,
                        cx.listener(move |this, _, window, cx| {
                            this.new_chat_in_project(id, window, cx);
                        }),
                    )),
            )
            .children(
                self.projects
                    .problem
                    .clone()
                    .map(|p| div().text_size(px(12.)).text_color(t.error).child(p)),
            )
            .child(section(tr("Instructions for every chat in this project")))
            .child(secondary(
                &t,
                tr(
                    "Sent before each chat's own instructions. Use them for what the chats \
                     share: a role, a language, background the model should know.",
                ),
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(t.divider)
                    .bg(t.bg)
                    .line_height(px(22.))
                    .max_h(px(240.))
                    .child(self.projects.instructions.clone()),
            )
            .child(div().flex().child(button(
                "project-instructions-save",
                tr("Save instructions"),
                ButtonKind::Secondary,
                &t,
                cx.listener(|this, _, _, cx| this.save_project_instructions(cx)),
            )))
            .child(section(tr("Model for new chats")))
            .child(model_picker)
            .child(section(tr("Chats")))
            .map(|d| {
                if chats.is_empty() {
                    d.child(secondary(
                        &t,
                        tr(
                            "None yet. New chat starts one here, and Move to in a chat's menu \
                             brings one in.",
                        ),
                    ))
                } else {
                    d.children(chat_rows)
                }
            })
            .child(div().pt(px(16.)).child(delete));
        scroll_area("project-page", &self.theme, |d| {
            d.bg(t.bg)
                .flex()
                .flex_col()
                .items_center()
                .px(px(24.))
                .py(px(32.))
                .child(column)
        })
        .into_any_element()
    }
}

fn sort(list: &mut [Project]) {
    list.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a.id.cmp(&b.id))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(id: i64, project_id: Option<i64>) -> Chat {
        Chat {
            id,
            title: String::new(),
            model_id: None,
            instructions: None,
            context_from: None,
            project_id,
            remote_model_id: None,
            pinned: false,
            created_at: 0,
            updated_at: 0,
        }
    }

    fn project(id: i64) -> Project {
        Project {
            id,
            name: format!("p{id}"),
            instructions: None,
            model_id: None,
            created_at: 0,
        }
    }

    #[test]
    fn open_projects_list_their_chats_and_the_rest_follow() {
        let projects = [project(1), project(2)];
        let chats = [
            chat(10, None),
            chat(11, Some(1)),
            chat(12, Some(2)),
            chat(13, Some(9)),
        ];
        let open: HashSet<i64> = [1].into();
        assert_eq!(
            side_rows(&projects, &open, &chats, 0),
            [
                SideRow::Project(1),
                SideRow::Chat(11, true),
                SideRow::Project(2),
                SideRow::When(Age::Today),
                SideRow::Chat(10, false),
                SideRow::Chat(13, false),
            ]
        );
    }

    #[test]
    fn chats_are_grouped_by_the_day_they_were_last_used() {
        let day = 86_400;
        let midnight = 100 * day;
        let ages = [
            (midnight + 5, Age::Today),
            (midnight, Age::Today),
            (midnight - 1, Age::Yesterday),
            (midnight - day - 1, Age::Week),
            (midnight - 8 * day, Age::Month),
            (midnight - 40 * day, Age::Older),
        ];
        for (used, age) in ages {
            assert_eq!(Age::of(used, midnight), age);
        }
    }

    #[test]
    fn a_pinned_chat_is_listed_once_above_everything() {
        let mut chats = [chat(10, None), chat(11, Some(1)), chat(12, Some(1))];
        chats[1].pinned = true;
        let open: HashSet<i64> = [1].into();
        assert_eq!(
            side_rows(&[project(1)], &open, &chats, 0),
            [
                SideRow::Chat(11, false),
                SideRow::Project(1),
                SideRow::Chat(12, true),
                SideRow::When(Age::Today),
                SideRow::Chat(10, false),
            ]
        );
    }

    #[test]
    fn project_instructions_come_first() {
        assert_eq!(
            combined_instructions(Some("Be brief."), Some("Answer in Ukrainian.")).as_deref(),
            Some("Be brief.\n\nAnswer in Ukrainian.")
        );
        assert_eq!(combined_instructions(None, Some("c")).as_deref(), Some("c"));
        assert_eq!(combined_instructions(Some("p"), None).as_deref(), Some("p"));
        assert_eq!(combined_instructions(None, None), None);
    }
}
