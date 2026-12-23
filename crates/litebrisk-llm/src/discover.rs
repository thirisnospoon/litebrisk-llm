//! Discover: GGUF models on Hugging Face, with what each file needs from this computer
//! before it is downloaded (docs/adr/0010-discover.md). The network is used only while
//! this page is open, and only for what the user asked for.

use std::collections::HashMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use domain::fit::{Assessment, Estimate, Memory, Verdict, assess};
use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Subscription, div,
    prelude::FluentBuilder, px,
};
use hub::{Hit, HubError, Kind, MAX_RESULTS, PAGE, Query, RemoteFile, Repo, RepoId, Sort};
use net::{Cancel, FetchError, Net};
use runtime::{HeaderCache, PICKS, Source};

use crate::format::{self, ago};
use crate::icons::icon;
use crate::model_settings::context_choice;
use crate::models_page::fit_summary;
use crate::picks::Wanted;
use crate::runtime_page::RuntimeState;
use crate::shell::{Shell, secondary};
use crate::text::{count, tr};
use crate::text_area::{Edited, Submitted, TextArea};
use crate::theme::Theme;
use crate::widgets::{
    ButtonKind, button, checkbox, heading, segment, segments, text_button, tooltip, unavailable,
};

/// Parameter counts at the edges of the size filter. Models are named after rounded
/// counts: a "4B" has up to 4.4 billion, an "8B" 8.0 to 8.3, a "20B" up to 21.
const TINY_MAX: u64 = 4_500_000_000;
const SMALL_MAX: u64 = 8_500_000_000;
const MEDIUM_MAX: u64 = 21_500_000_000;
/// A search starts this long after the last key typed, so that a word is asked for once,
/// not once per letter.
const TYPING_PAUSE: Duration = Duration::from_millis(450);
/// The suggested file leaves this share of the memory for models to the context and the
/// rest of the computer.
const SUGGEST_SHARE_PERCENT: u64 = 60;

pub(crate) struct Discover {
    pub(crate) search: Entity<TextArea>,
    query: Query,
    size: Size,
    results: Results,
    /// More results were asked for; the ones shown stay until they arrive.
    loading_more: bool,
    /// Counts edits to the search box: a pause in typing searches only if no key came
    /// after it.
    typed: u64,
    /// Answers to an older search or repository are dropped.
    generation: u64,
    /// Stops what the page is waiting for when it closes or asks something new.
    cancel: Cancel,
    open: Option<Opened>,
    /// All the picks that fit, not only the three around the recommended one.
    all_picks: bool,
    _submitted: Subscription,
    _edited: Subscription,
}

enum Results {
    /// Nothing asked yet: the first search runs when the page opens.
    Idle,
    Loading,
    Loaded(Vec<Hit>),
    Failed(SharedString),
}

/// The size filter, applied to what Hugging Face sent: its own parameter counts are not
/// reliable enough to filter on its side (see `hub::MIN_PARAMS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Size {
    Any,
    Tiny,
    Small,
    Medium,
    Large,
}

impl Size {
    const ALL: [Size; 5] = [
        Size::Any,
        Size::Tiny,
        Size::Small,
        Size::Medium,
        Size::Large,
    ];

    fn holds(self, params: Option<u64>) -> bool {
        match (self, params) {
            (Size::Any, _) => true,
            (_, None) => false,
            (Size::Tiny, Some(n)) => n <= TINY_MAX,
            (Size::Small, Some(n)) => n > TINY_MAX && n <= SMALL_MAX,
            (Size::Medium, Some(n)) => n > SMALL_MAX && n <= MEDIUM_MAX,
            (Size::Large, Some(n)) => n > MEDIUM_MAX,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Size::Any => tr("Any size"),
            Size::Tiny => tr("Up to 4B"),
            Size::Small => tr("4B to 8B"),
            Size::Medium => tr("9B to 20B"),
            Size::Large => tr("Over 20B"),
        }
    }

    fn key(self) -> &'static str {
        match self {
            Size::Any => "any",
            Size::Tiny => "up-to-4b",
            Size::Small => "4b-to-8b",
            Size::Medium => "9b-to-20b",
            Size::Large => "over-20b",
        }
    }

    fn from_key(key: &str) -> Option<Size> {
        Size::ALL.into_iter().find(|s| s.key() == key)
    }
}

/// A repository being looked at.
struct Opened {
    id: RepoId,
    /// `None` while it loads.
    repo: Option<Result<Repo, SharedString>>,
    /// What each file needs, by its path, for the files asked about.
    fits: HashMap<String, RemoteFit>,
}

enum RemoteFit {
    Checking,
    Known {
        estimate: Estimate,
        memory: Memory,
        assessment: Assessment,
    },
    Failed(SharedString),
}

impl Discover {
    pub(crate) fn new(theme: Theme, view: &store::DiscoverView, cx: &mut Context<Shell>) -> Self {
        let search = cx.new(|cx| {
            TextArea::new(
                "Search Hugging Face, for example qwen, llama or mistral".into(),
                theme,
                cx,
            )
        });
        let submitted = cx.subscribe(&search, |this, _, _: &Submitted, cx| this.run_search(cx));
        let edited = cx.subscribe(&search, |this, _, _: &Edited, cx| this.typed(cx));
        let mut kinds: Vec<Kind> = Vec::new();
        for kind in view.kinds.iter().filter_map(|k| Kind::from_key(k)) {
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
        Self {
            search,
            query: Query {
                sort: Sort::from_key(&view.sort).unwrap_or_default(),
                kinds,
                ..Query::default()
            },
            size: Size::from_key(&view.size).unwrap_or(Size::Any),
            results: Results::Idle,
            loading_more: false,
            typed: 0,
            generation: 0,
            cancel: Cancel::new(),
            open: None,
            all_picks: false,
            _submitted: submitted,
            _edited: edited,
        }
    }
}

/// The start of `file` and its parsed header: kept from before, or fetched and kept.
async fn header_of(
    net: &Net,
    cache: &HeaderCache,
    repo: &RepoId,
    sha: &str,
    file: &RemoteFile,
    cancel: &Cancel,
) -> Result<(Vec<u8>, gguf::Header), hub::HeaderError> {
    let kept = cache.get(&file.sha256).and_then(|bytes| {
        let header = gguf::Header::read(bytes.as_slice()).ok()?;
        header.check_len(file.size).ok()?;
        Some((bytes, header))
    });
    if let Some(kept) = kept {
        return Ok(kept);
    }
    let (mut bytes, header) = hub::header(net, repo, sha, file, cancel).await?;
    // The planner reads nothing past the header.
    bytes.truncate(usize::try_from(header.data_offset).unwrap_or(usize::MAX));
    // Only a header that read as one is kept; one that is not is fetched again.
    let _ = cache.put(&file.sha256, &bytes);
    Ok((bytes, header))
}

impl Shell {
    /// The page opened: the first search, if none ran yet.
    pub(crate) fn discover_opened(&mut self, cx: &mut Context<Self>) {
        if matches!(self.discover.results, Results::Idle) {
            self.run_search(cx);
        }
    }

    /// The page closed: whatever it waits for stops, and an unfinished answer is asked
    /// again next time.
    pub(crate) fn discover_closed(&mut self) {
        self.discover.cancel.cancel();
        self.discover.cancel = Cancel::new();
        self.discover.generation += 1;
        if matches!(self.discover.results, Results::Loading) {
            self.discover.results = Results::Idle;
        }
        if let Some(open) = &mut self.discover.open {
            if open.repo.is_none() {
                self.discover.open = None;
            } else {
                open.fits
                    .retain(|_, fit| !matches!(fit, RemoteFit::Checking));
            }
        }
    }

    /// Esc on a repository goes back to the results.
    pub(crate) fn discover_escape(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.showing_discover() || self.discover.open.is_none() {
            return false;
        }
        self.close_repo(cx);
        true
    }

    /// Plans made for other settings answer an old question: they are dropped, one still
    /// running is stopped, and the suggested file is estimated again.
    pub(crate) fn forget_remote_fits(&mut self, cx: &mut Context<Self>) {
        let memory = self.model_memory();
        let Some(open) = &self.discover.open else {
            return;
        };
        let Some(Ok(repo)) = &open.repo else { return };
        let suggested = suggest(&repo.files, memory);
        let path = suggested.map(|ix| repo.files[ix].path.clone());
        if open.fits.values().any(|f| matches!(f, RemoteFit::Checking)) {
            self.restart();
        }
        if let Some(open) = &mut self.discover.open {
            open.fits.clear();
        }
        if let Some(path) = path {
            self.check_fit(path, cx);
        }
    }

    fn restart(&mut self) -> (Cancel, u64) {
        self.discover.cancel.cancel();
        self.discover.cancel = Cancel::new();
        self.discover.generation += 1;
        (self.discover.cancel.clone(), self.discover.generation)
    }

    /// A new search: the first page of results for what the box and filters say.
    fn run_search(&mut self, cx: &mut Context<Self>) {
        let text = self.discover.search.read(cx).text().trim().to_owned();
        self.discover.query.text = text;
        self.discover.query.limit = PAGE;
        self.discover.open = None;
        self.discover.results = Results::Loading;
        self.fetch_results(cx);
    }

    /// The same search with another page of results; those shown stay until they come.
    fn show_more(&mut self, cx: &mut Context<Self>) {
        if self.discover.loading_more || self.discover.query.limit >= MAX_RESULTS {
            return;
        }
        self.discover.query.limit = (self.discover.query.limit + PAGE).min(MAX_RESULTS);
        self.discover.loading_more = true;
        self.fetch_results(cx);
    }

    fn fetch_results(&mut self, cx: &mut Context<Self>) {
        let (cancel, generation) = self.restart();
        // Off the UI thread: the answer is parsed there too.
        let work =
            cx.background_executor()
                .spawn(hub::search(&self.net, &self.discover.query, &cancel));
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.discover.generation != generation {
                    return;
                }
                this.discover.loading_more = false;
                this.discover.results = match result {
                    Ok(hits) => Results::Loaded(hits),
                    Err(error) => Results::Failed(hub_problem(&error)),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// A key in the search box: searches once typing pauses, if the words changed.
    fn typed(&mut self, cx: &mut Context<Self>) {
        self.discover.typed += 1;
        let typed = self.discover.typed;
        let pause = cx.background_executor().timer(TYPING_PAUSE);
        cx.spawn(async move |this, cx| {
            pause.await;
            let _ = this.update(cx, |this, cx| {
                let text = this.discover.search.read(cx).text().trim().to_owned();
                if this.discover.typed == typed
                    && this.showing_discover()
                    && this.discover.open.is_none()
                    && text != this.discover.query.text
                {
                    this.run_search(cx);
                }
            });
        })
        .detach();
    }

    fn set_sort(&mut self, sort: Sort, cx: &mut Context<Self>) {
        if self.discover.query.sort != sort {
            self.discover.query.sort = sort;
            self.remember_view(cx);
            self.run_search(cx);
        }
    }

    fn toggle_kind(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let kinds = &mut self.discover.query.kinds;
        match kinds.iter().position(|k| *k == kind) {
            Some(ix) => {
                kinds.remove(ix);
            }
            None => kinds.push(kind),
        }
        self.remember_view(cx);
        self.run_search(cx);
    }

    fn set_size(&mut self, size: Size, cx: &mut Context<Self>) {
        self.discover.size = size;
        self.remember_view(cx);
        cx.notify();
    }

    /// Back to every size and kind; the words and the order stay.
    fn clear_filters(&mut self, cx: &mut Context<Self>) {
        let had_kinds = !self.discover.query.kinds.is_empty();
        self.discover.query.kinds.clear();
        self.discover.size = Size::Any;
        self.remember_view(cx);
        if had_kinds {
            self.run_search(cx);
        } else {
            cx.notify();
        }
    }

    /// The order and filters are kept for the next start.
    fn remember_view(&mut self, cx: &mut Context<Self>) {
        let d = &self.discover;
        self.settings.discover = store::DiscoverView {
            sort: d.query.sort.key().to_owned(),
            size: d.size.key().to_owned(),
            kinds: d.query.kinds.iter().map(|k| k.key().to_owned()).collect(),
        };
        self.save_settings(cx);
    }

    fn open_repo(&mut self, id: &RepoId, cx: &mut Context<Self>) {
        let (cancel, generation) = self.restart();
        self.discover.open = Some(Opened {
            id: id.clone(),
            repo: None,
            fits: HashMap::new(),
        });
        let work = cx
            .background_executor()
            .spawn(hub::repo(&self.net, id, &cancel));
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.discover.generation != generation {
                    return;
                }
                let memory = this.model_memory();
                let Some(open) = &mut this.discover.open else {
                    return;
                };
                let suggested = result.as_ref().ok().and_then(|repo| {
                    suggest(&repo.files, memory).map(|ix| repo.files[ix].path.clone())
                });
                open.repo = Some(result.map_err(|e| hub_problem(&e)));
                if let Some(path) = suggested {
                    this.check_fit(path, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn close_repo(&mut self, cx: &mut Context<Self>) {
        self.restart();
        self.discover.open = None;
        cx.notify();
    }

    /// Estimates one file from its header: the one kept from before, or the start of the
    /// file fetched now. One at a time.
    fn check_fit(&mut self, path: String, cx: &mut Context<Self>) {
        let RuntimeState::Installed(runtime_dir) = &self.runtime else {
            return;
        };
        let runtime_dir = runtime_dir.clone();
        let Some(memory) = self.model_memory() else {
            return;
        };
        let Some(open) = &mut self.discover.open else {
            return;
        };
        if open.fits.values().any(|f| matches!(f, RemoteFit::Checking)) {
            return;
        }
        let Some(Ok(repo)) = &open.repo else { return };
        let Some(file) = repo.files.iter().find(|f| f.path == path).cloned() else {
            return;
        };
        let projector = repo.projector_for(&file).map_or(0, |p| p.size);
        let (id, sha) = (repo.id.clone(), repo.sha.clone());
        open.fits.insert(path.clone(), RemoteFit::Checking);
        let generation = self.discover.generation;
        let cancel = self.discover.cancel.clone();
        let net = self.net.clone();
        let cache = HeaderCache::new(&self.folder_cache());
        let scratch = self.folder_cache().join("plan");
        let choice = context_choice(&self.settings);
        let cpu_only = self.cpu_only();
        cx.spawn(async move |this, cx| {
            let size = file.size;
            let fetched = cx
                .background_executor()
                .spawn(async move { header_of(&net, &cache, &id, &sha, &file, &cancel).await })
                .await;
            let planned = match fetched {
                Ok((bytes, header)) => {
                    let model_max = header.context_length().and_then(|n| u32::try_from(n).ok());
                    let target = runtime::Target {
                        wanted: choice.wanted(model_max),
                        memory,
                        cpu_only,
                        projector,
                    };
                    cx.background_executor()
                        .spawn(async move {
                            runtime::plan_header(&runtime_dir, &scratch, &bytes, size, target)
                        })
                        .await
                        .map_err(|e| format!("{}.", format::sentence(&e.to_string())))
                }
                Err(hub::HeaderError::Hub(HubError::Fetch(FetchError::Cancelled))) => return,
                Err(hub::HeaderError::Hub(HubError::Refused)) => Err(tr(
                    "Hugging Face shares this file only with an account that accepted the \
                     model's terms, so whether it fits cannot be read yet.",
                )
                .to_owned()),
                Err(error) => Err(tr!(
                    "Its start could not be read: {error}.",
                    error = format::sentence(&error.to_string())
                )),
            };
            let _ = this.update(cx, |this, cx| {
                if this.discover.generation != generation {
                    return;
                }
                let Some(open) = &mut this.discover.open else {
                    return;
                };
                let fit = match planned {
                    Ok(plan) => RemoteFit::Known {
                        assessment: assess(&plan.estimate, plan.memory),
                        estimate: plan.estimate,
                        memory: plan.memory,
                    },
                    Err(message) => RemoteFit::Failed(message.into()),
                };
                open.fits.insert(path, fit);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn discover_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let body = match &self.discover.open {
            Some(open) => self.repo_view(open, cx),
            None => self.search_view(cx),
        };
        div()
            .id("discover-page")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .px(px(32.))
            .py(px(24.))
            .child(div().w_full().max_w(px(820.)).child(body))
            .into_any_element()
    }

    fn search_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let d = &self.discover;
        let query = &d.query;
        let sort = |id: &'static str, label: &str, value: Sort, cx: &mut Context<Self>| {
            segment(
                id,
                label,
                query.sort == value,
                &t,
                cx.listener(move |this, _, _, cx| this.set_sort(value, cx)),
            )
        };
        let size = |value: Size, cx: &mut Context<Self>| {
            segment(
                ("size", value as u64),
                value.label(),
                d.size == value,
                &t,
                cx.listener(move |this, _, _, cx| this.set_size(value, cx)),
            )
        };
        let kinds = Kind::ALL.into_iter().map(|kind| {
            checkbox(
                ("kind", kind as u64),
                kind_label(kind),
                query.kinds.contains(&kind),
                &t,
                cx.listener(move |this, _, _, cx| this.toggle_kind(kind, cx)),
            )
            .into_any_element()
        });
        let kinds: Vec<AnyElement> = kinds.collect();
        let search_box = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(t.divider)
                    .bg(t.bg)
                    .line_height(px(20.))
                    .child(icon("search", 16., t.text_muted))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(d.search.clone()),
                    ),
            )
            .child(button(
                "discover-search",
                tr("Search"),
                ButtonKind::Primary,
                &t,
                cx.listener(|this, _, _, cx| this.run_search(cx)),
            ));
        let filters = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(12.))
            .child(
                segments(&t)
                    .child(sort(
                        "sort-downloads",
                        tr("Most downloaded"),
                        Sort::Downloads,
                        cx,
                    ))
                    .child(sort("sort-trending", tr("Trending"), Sort::Trending, cx))
                    .child(sort("sort-likes", tr("Most liked"), Sort::Likes, cx))
                    .child(sort("sort-newest", tr("Newest"), Sort::Newest, cx)),
            )
            .child(segments(&t).children(Size::ALL.map(|s| size(s, cx))));
        let filtered = !query.kinds.is_empty() || d.size != Size::Any;
        let kinds_row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(16.))
            .children(kinds)
            .when(filtered, |row| {
                row.child(text_button(
                    "discover-clear",
                    Some("x"),
                    tr("Clear filters"),
                    &t,
                    cx.listener(|this, _, _, cx| this.clear_filters(cx)),
                ))
            });
        let plain = query.text.is_empty() && !filtered;
        let recommended = plain.then(|| self.recommended_picks(cx));
        let results = self.results_view(cx);
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("Discover")),
            )
            .child(secondary(
                &t,
                tr(
                    "GGUF models on Hugging Face, the format llama.cpp runs. Each file shows \
                     whether it fits before you download it. Searching sends your words to \
                     huggingface.co.",
                ),
            ))
            .child(search_box)
            .child(filters)
            .child(kinds_row)
            .children(recommended)
            .child(results)
            .into_any_element()
    }

    /// The built-in picks that fit, above the results until the user narrows them.
    fn recommended_picks(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let memory = self.model_memory();
        let recommended = self.recommended(memory);
        let choice = context_choice(&self.settings);
        let fitting: Vec<usize> = PICKS
            .iter()
            .enumerate()
            .filter(|(_, pick)| {
                memory.is_none_or(|m| pick.assess(m, choice).1.verdict != Verdict::WillNotFit)
            })
            .map(|(ix, _)| ix)
            .collect();
        // One quicker, the recommended one, one better and slower.
        let shown: &[usize] = if self.discover.all_picks {
            &fitting
        } else {
            let at = recommended
                .and_then(|r| fitting.iter().position(|ix| *ix == r))
                .unwrap_or(fitting.len().saturating_sub(1));
            let start = at.saturating_sub(1);
            &fitting[start..(start + 3).min(fitting.len())]
        };
        let hidden = fitting.len() - shown.len();
        let cards: Vec<AnyElement> = shown
            .iter()
            .map(|&ix| self.pick_card(ix, &PICKS[ix], memory, recommended, &t, cx))
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pt(px(6.))
            .child(heading(&t, tr("Picked for this computer")))
            .children(cards)
            .when(hidden > 0, |d| {
                d.child(div().flex().child(text_button(
                    "picks-all",
                    Some("chevron-down"),
                    tr!("Show {hidden} more", hidden),
                    &t,
                    cx.listener(|this, _, _, cx| {
                        this.discover.all_picks = true;
                        cx.notify();
                    }),
                )))
            })
            .child(div().pt(px(6.)).child(heading(&t, tr("On Hugging Face"))))
            .into_any_element()
    }

    fn results_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let d = &self.discover;
        let note = |text: SharedString| div().py(px(16.)).child(secondary(&t, text));
        match &d.results {
            Results::Idle | Results::Loading => {
                note(tr("Searching Hugging Face\u{2026}").into()).into_any_element()
            }
            Results::Failed(problem) => div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(8.))
                .py(px(12.))
                .child(div().text_color(t.error).child(problem.clone()))
                .child(button(
                    "discover-retry",
                    tr("Try again"),
                    ButtonKind::Secondary,
                    &t,
                    cx.listener(|this, _, _, cx| this.run_search(cx)),
                ))
                .children(self.settings_link("discover-settings", problem, cx))
                .into_any_element(),
            Results::Loaded(hits) => {
                let shown: Vec<&Hit> = hits.iter().filter(|h| d.size.holds(h.params)).collect();
                let hidden = hits.len() - shown.len();
                // A full page suggests Hugging Face has more.
                let more = hits.len() >= d.query.limit && d.query.limit < MAX_RESULTS;
                let hidden_note = (hidden > 0).then(|| {
                    let text = if shown.is_empty() {
                        tr!(
                            "None of the first {count} results is {size}. Show more to look \
                             further.",
                            count = hits.len(),
                            size = size_phrase(d.size)
                        )
                    } else {
                        count!(
                            hidden,
                            "1 result of another size is hidden.",
                            "{n} results of another size are hidden."
                        )
                    };
                    secondary(&t, text)
                });
                if hits.is_empty() {
                    return note(
                        tr("Nothing on Hugging Face matches. Try other words or fewer filters.")
                            .into(),
                    )
                    .into_any_element();
                }
                let more_button = more.then(|| {
                    div().flex().pt(px(6.)).child(if d.loading_more {
                        unavailable(
                            "discover-more",
                            tr("Loading\u{2026}"),
                            tr("Asking Hugging Face for more"),
                            &t,
                        )
                    } else {
                        button(
                            "discover-more",
                            tr("Show more"),
                            ButtonKind::Secondary,
                            &t,
                            cx.listener(|this, _, _, cx| this.show_more(cx)),
                        )
                    })
                });
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(
                        shown
                            .into_iter()
                            .enumerate()
                            .map(|(ix, hit)| self.hit_row(ix, hit, now, cx)),
                    )
                    .children(hidden_note.map(|n| div().pt(px(8.)).child(n)))
                    .children(more_button)
                    .into_any_element()
            }
        }
    }

    fn hit_row(&self, ix: usize, hit: &Hit, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let (hover, press) = (t.hover, t.press);
        let mut facts = Vec::new();
        if let Some(params) = hit.params {
            facts.push(params_label(params));
        }
        facts.push(tr!("{count} downloads", count = count_label(hit.downloads)));
        if hit.likes > 0 {
            facts.push(tr!("{count} likes", count = count_label(hit.likes)));
        }
        facts.push(license_label(hit.license.as_deref()));
        if let Some(updated) = hit.updated {
            facts.push(tr!("updated {when}", when = ago(now, updated)));
        }
        let downloaded = self.repo_listed(hit.id.author(), hit.id.name());
        let id = hit.id.clone();
        div()
            .id(("hit", ix))
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(12.))
            .py(px(10.))
            .rounded(px(8.))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .active(move |s| s.bg(press))
            .on_click(cx.listener(move |this, _, _, cx| this.open_repo(&id, cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .min_w_0()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(hit.id.name().to_owned()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(12.))
                                    .text_color(t.text_muted)
                                    .child(tr!("by {author}", author = hit.id.author())),
                            )
                            .children(hit.kinds.iter().map(|k| tag(&t, kind_label(*k))))
                            .when(hit.gated, |d| d.child(tag(&t, tr("Needs account"))))
                            .when(downloaded, |d| {
                                d.child(tag(&t, tr("Downloaded")).text_color(t.ok))
                            }),
                    )
                    .child(secondary(&t, facts.join(" \u{b7} "))),
            )
            .child(icon("chevron-right", 16., t.text_muted))
            .into_any_element()
    }

    fn repo_view(&self, open: &Opened, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let back = div().flex().child(text_button(
            "discover-back",
            Some("arrow-left"),
            tr("Discover"),
            &t,
            cx.listener(|this, _, _, cx| this.close_repo(cx)),
        ));
        let title = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(open.id.name().to_owned()),
            )
            .child(
                div()
                    .text_color(t.text_muted)
                    .child(tr!("by {author}", author = open.id.author())),
            );
        let body: AnyElement = match &open.repo {
            None => secondary(&t, tr("Reading the list of files\u{2026}")).into_any_element(),
            Some(Err(problem)) => div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(8.))
                .child(div().text_color(t.error).child(problem.clone()))
                .child(button(
                    "repo-retry",
                    tr("Try again"),
                    ButtonKind::Secondary,
                    &t,
                    {
                        let id = open.id.clone();
                        cx.listener(move |this, _, _, cx| this.open_repo(&id, cx))
                    },
                ))
                .into_any_element(),
            Some(Ok(repo)) => self.repo_files(open, repo, cx),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(back)
            .child(title)
            .child(body)
            .into_any_element()
    }

    fn repo_files(&self, open: &Opened, repo: &Repo, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let memory = self.model_memory();
        let suggested = suggest(&repo.files, memory);
        let facts = tr!(
            "{license} \u{b7} {downloads} downloads in the last month \u{b7} {files} files",
            license = license_label(repo.license.as_deref()),
            downloads = count_label(repo.downloads),
            files = repo.files.len()
        );
        let mut notes: Vec<AnyElement> = Vec::new();
        if repo.gated {
            let page = format!("https://huggingface.co/{}", repo.id);
            let signed_in = self.net.has_token();
            let (text, action): (&'static str, AnyElement) = if signed_in {
                (
                    tr(
                        "Its author shares it with accounts that accept their terms. Accept them \
                         on its page on huggingface.co while signed in, then download here.",
                    ),
                    text_button(
                        "gated-page",
                        Some("external-link"),
                        tr("Open on Hugging Face"),
                        &t,
                        move |_, _, cx| cx.open_url(&page),
                    )
                    .into_any_element(),
                )
            } else {
                (
                    tr(
                        "This model needs a Hugging Face account and its author's approval. Add \
                         a token in Settings > Network to download it.",
                    ),
                    text_button(
                        "gated-settings",
                        Some("settings-2"),
                        tr("Add a token"),
                        &t,
                        cx.listener(|this, _, _, cx| {
                            this.open_settings(crate::shell::SettingsSection::Network, cx)
                        }),
                    )
                    .into_any_element(),
                )
            };
            notes.push(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(4.))
                    .child(note_line(&t, text))
                    .child(action)
                    .into_any_element(),
            );
        }
        if repo.split > 0 {
            notes.push(
                note_line(
                    &t,
                    tr("Some files are split into parts; the app does not download those yet."),
                )
                .into_any_element(),
            );
        }
        let planner = match &self.runtime {
            RuntimeState::Installed(_) => None,
            _ => Some(
                note_line(
                    &t,
                    tr(
                        "Whether a file fits is known once llama.cpp is installed. It comes with \
                         the first model you download.",
                    ),
                )
                .into_any_element(),
            ),
        };
        // The suggested file first, the rest largest first.
        let order = suggested
            .into_iter()
            .chain((0..repo.files.len()).filter(|ix| Some(*ix) != suggested));
        let files: Vec<AnyElement> = order
            .map(|ix| self.file_row(open, repo, ix, &repo.files[ix], suggested == Some(ix), cx))
            .collect();
        let empty = files.is_empty().then(|| {
            secondary(
                &t,
                if repo.hidden > 0 {
                    tr(
                        "Hugging Face lists this repository's files only for an account that may \
                         download them.",
                    )
                } else {
                    tr("This repository has no single-file GGUF models the app can download.")
                },
            )
        });
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(secondary(&t, facts))
            .children(notes)
            .children(planner)
            .children(empty)
            .children(files)
            .into_any_element()
    }

    fn file_row(
        &self,
        open: &Opened,
        repo: &Repo,
        ix: usize,
        file: &RemoteFile,
        suggested: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.theme;
        let name = file.name().to_owned();
        let source = |file: &RemoteFile| Source {
            author: repo.id.author().to_owned(),
            repo: repo.id.name().to_owned(),
            revision: repo.sha.clone(),
            path: file.path.clone(),
            size: file.size,
            sha256: file.sha256,
        };
        let projector = repo.projector_for(file);
        let wanted = Wanted::File {
            source: Box::new(source(file)),
            name: name.clone(),
            projector: projector.map(|p| Box::new(source(p))),
        };
        let images = projector.map(|p| {
            div()
                .flex_none()
                .text_size(px(12.))
                .text_color(t.text_muted)
                .child(tr!("Reads images, +{size}", size = format::bytes(p.size)))
        });
        let key = 10_000 + ix as u64;
        let action: AnyElement = if repo.gated && !self.net.has_token() {
            secondary(&t, tr("Needs an account")).into_any_element()
        } else {
            self.download_action(&wanted, key, suggested, &t, cx)
        };
        let installed = matches!(self.runtime, RuntimeState::Installed(_));
        let checking = open.fits.values().any(|f| matches!(f, RemoteFit::Checking));
        let (fit, ask): (Option<AnyElement>, Option<AnyElement>) = match open.fits.get(&file.path) {
            Some(RemoteFit::Known {
                estimate,
                memory,
                assessment,
            }) => (
                Some(
                    fit_summary(("remote-fit", key), estimate, *memory, assessment, None, &t)
                        .into_any_element(),
                ),
                None,
            ),
            Some(RemoteFit::Checking) => (
                Some(
                    secondary(
                        &t,
                        tr("Reading the start of the file to see whether it fits\u{2026}"),
                    )
                    .into_any_element(),
                ),
                None,
            ),
            Some(RemoteFit::Failed(message)) => (
                Some(secondary(&t, message.clone()).into_any_element()),
                None,
            ),
            None if checking => (None, None),
            None if installed => {
                let path = file.path.clone();
                (
                    None,
                    Some(
                        text_button(
                            ("fit-check", key),
                            None,
                            tr("Will it fit?"),
                            &t,
                            cx.listener(move |this, _, _, cx| this.check_fit(path.clone(), cx)),
                        )
                        .into_any_element(),
                    ),
                )
            }
            None => (None, None),
        };
        // Suggested only while nothing says it will not fit.
        let recommended = suggested
            && match open.fits.get(&file.path) {
                Some(RemoteFit::Known { assessment, .. }) => {
                    assessment.verdict != Verdict::WillNotFit
                }
                Some(RemoteFit::Checking) => false,
                Some(RemoteFit::Failed(_)) | None => {
                    self.model_memory().is_some_and(|m| leaves_room(file, m))
                }
            };
        let quant = hub::quant(&name).map(str::to_owned);
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .px(px(14.))
            .py(px(10.))
            .rounded(px(8.))
            .border_1()
            .border_color(if suggested { t.focus_ring } else { t.divider })
            .bg(t.bg)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .children(quant.map(|q| {
                        let known = hub::quality(&q);
                        let tip =
                            known.map_or(tr("How the model was compressed"), |k| tr(k.means()));
                        div()
                            .id(("quality", key))
                            .flex_none()
                            .w(px(144.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .tooltip(tooltip(format!("{q}: {tip}"), t))
                            .child(known.map_or(q, |k| tr(k.name()).to_owned()))
                    }))
                    .child(
                        div()
                            .flex_none()
                            .w(px(64.))
                            .text_size(px(12.))
                            .text_color(t.text_muted)
                            .child(format::bytes(file.size)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .text_color(t.text_muted)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(file.path.clone()),
                    )
                    .children(images)
                    .when(recommended, |d| {
                        d.child(
                            div()
                                .flex_none()
                                .text_size(px(12.))
                                .text_color(t.ok)
                                .child(tr("Suggested")),
                        )
                    })
                    .children(ask)
                    .child(action),
            )
            .children(fit)
            .children(self.download_failure(&wanted, key, cx))
            .into_any_element()
    }
}

/// Whether `file` leaves the context and the rest of the computer enough of `memory`.
fn leaves_room(file: &RemoteFile, memory: Memory) -> bool {
    file.size <= memory.room() / 100 * SUGGEST_SHARE_PERCENT
}

/// The file to look at first: `Q4_K_M`, the usual balance of size and quality, unless it
/// is too large; then the largest that leaves room in the memory for models; failing that
/// the smallest.
fn suggest(files: &[RemoteFile], memory: Option<Memory>) -> Option<usize> {
    let room = |f: &RemoteFile| memory.is_some_and(|m| leaves_room(f, m));
    if let Some(ix) = files.iter().position(|f| {
        hub::quant(f.name()).is_some_and(|q| q.eq_ignore_ascii_case("Q4_K_M"))
            && (memory.is_none() || room(f))
    }) {
        return Some(ix);
    }
    files
        .iter()
        .enumerate()
        .filter(|(_, f)| room(f))
        .max_by_key(|(_, f)| f.size)
        .or_else(|| files.iter().enumerate().min_by_key(|(_, f)| f.size))
        .map(|(ix, _)| ix)
}

/// What failed, in a sentence for the page.
fn hub_problem(error: &HubError) -> SharedString {
    match error {
        HubError::Fetch(FetchError::Offline) => {
            tr("Work offline is on. Turn it off in Settings > Network to search Hugging Face.")
                .into()
        }
        other => format!("{}.", format::sentence(&other.to_string())).into(),
    }
}

/// "up to 4B" and the like, inside a sentence.
fn size_phrase(size: Size) -> String {
    match size {
        Size::Any => tr("of any size").to_owned(),
        other => {
            let label = other.label();
            let first = label.chars().next().map_or(0, char::len_utf8);
            label[..first].to_lowercase() + &label[first..]
        }
    }
}

fn kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Uncensored => tr("Uncensored"),
        Kind::Coding => tr("Coding"),
        Kind::Reasoning => tr("Reasoning"),
        Kind::Vision => tr("Reads images"),
        Kind::Roleplay => tr("Roleplay"),
    }
}

fn license_label(license: Option<&str>) -> String {
    match license {
        Some(l) => tr!("{license} license", license = license_name(l)),
        None => tr("License not stated").to_owned(),
    }
}

/// Hugging Face's license ids in the form their owners write them.
fn license_name(id: &str) -> String {
    match id {
        "apache-2.0" => "Apache-2.0".to_owned(),
        "mit" => "MIT".to_owned(),
        "other" => tr("Own").to_owned(),
        _ => id.to_owned(),
    }
}

/// "8B", "1.7B", "600M": parameters as model names write them.
fn params_label(n: u64) -> String {
    let billions = n as f64 / 1e9;
    if billions >= 9.95 {
        format!("{billions:.0}B")
    } else if billions >= 1.0 {
        let text = format!("{billions:.1}");
        format!("{}B", text.strip_suffix(".0").unwrap_or(&text))
    } else {
        format!("{:.0}M", n as f64 / 1e6)
    }
}

/// "1.2M", "34K", "980".
fn count_label(n: u64) -> String {
    match n {
        0..1000 => n.to_string(),
        1000..1_000_000 => format!("{}K", n / 1000),
        _ => {
            let text = format!("{:.1}", n as f64 / 1e6);
            format!("{}M", text.strip_suffix(".0").unwrap_or(&text))
        }
    }
}

fn tag(t: &Theme, text: &'static str) -> gpui::Div {
    div()
        .flex_none()
        .px(px(6.))
        .rounded(px(4.))
        .border_1()
        .border_color(t.divider)
        .text_size(px(11.))
        .text_color(t.text_muted)
        .child(text)
}

fn note_line(t: &Theme, text: &'static str) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(12.))
        .text_color(t.text_muted)
        .child(icon("triangle-alert", 14., t.warning))
        .child(div().flex_1().min_w_0().child(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, size: u64) -> RemoteFile {
        RemoteFile {
            path: path.into(),
            size,
            sha256: [0; 32],
        }
    }

    const GIB: u64 = 1 << 30;

    #[test]
    fn the_suggested_file_is_q4_k_m_or_the_largest_that_leaves_room() {
        let memory = Memory {
            total: 16 * GIB,
            available: 10 * GIB,
            limit: 12 * GIB,
            discrete_gpu: None,
        };
        let files = [
            file("m-Q8_0.gguf", 9 * GIB),
            file("m-Q4_K_M.gguf", 5 * GIB),
            file("m-Q2_K.gguf", 3 * GIB),
        ];
        assert_eq!(suggest(&files, Some(memory)), Some(1));
        let files = [
            file("m-Q8_0.gguf", 9 * GIB),
            file("m-Q5_K_M.gguf", 6 * GIB),
            file("m-Q2_K.gguf", 3 * GIB),
        ];
        assert_eq!(suggest(&files, Some(memory)), Some(1));
        // Q4_K_M itself may be too large.
        let files = [
            file("m-Q4_K_M.gguf", 90 * GIB),
            file("m-Q2_K.gguf", 3 * GIB),
        ];
        assert_eq!(suggest(&files, Some(memory)), Some(1));
        assert_eq!(suggest(&files, None), Some(0));
        // Nothing leaves room: the smallest, which says why in its verdict.
        let files = [
            file("big-Q8_0.gguf", 90 * GIB),
            file("big-Q2_K.gguf", 40 * GIB),
        ];
        assert_eq!(suggest(&files, Some(memory)), Some(1));
        assert_eq!(suggest(&[], Some(memory)), None);
    }

    #[test]
    fn sizes_and_counts_read_as_people_write_them() {
        assert_eq!(params_label(8_190_735_360), "8.2B");
        assert_eq!(params_label(1_000_000_000), "1B");
        assert_eq!(params_label(20_914_757_184), "21B");
        assert_eq!(params_label(596_049_920), "596M");
        assert_eq!(count_label(980), "980");
        assert_eq!(count_label(34_567), "34K");
        assert_eq!(count_label(1_234_567), "1.2M");
        assert_eq!(count_label(2_000_000), "2M");
        assert!(Size::Tiny.holds(Some(4_022_468_096)));
        assert!(Size::Small.holds(Some(8_190_735_360)));
        assert!(!Size::Small.holds(Some(4_022_468_096)));
        assert!(Size::Medium.holds(Some(20_914_757_184)));
        assert!(Size::Large.holds(Some(32_000_000_000)));
        assert!(!Size::Small.holds(None) && Size::Any.holds(None));
        for size in Size::ALL {
            assert_eq!(Size::from_key(size.key()), Some(size));
        }
    }

    #[test]
    fn ages_are_coarse() {
        let day = 86_400;
        assert_eq!(ago(10 * day, 10 * day - 5), "today");
        assert_eq!(ago(10 * day, 9 * day), "1 day ago");
        assert_eq!(ago(100 * day, 70 * day), "30 days ago");
        assert_eq!(ago(100 * day, 40 * day), "2 months ago");
        assert_eq!(ago(800 * day, 0), "2 years ago");
        // A clock behind Hugging Face's.
        assert_eq!(ago(0, day), "today");
    }
}
