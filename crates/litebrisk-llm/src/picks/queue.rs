//! The models waiting to be downloaded. One is fetched at a time: a second would only split
//! the same connection (docs/adr/0008-model-downloads.md).

use gpui::SharedString;
use net::{Cancel, Progress};

use super::Wanted;

#[derive(Default)]
pub(crate) struct Queue {
    pub(super) active: Option<Active>,
    /// The rest, in the order they are fetched. While nothing is active none of them waits.
    pub(super) items: Vec<Item>,
    /// The list of it is open.
    pub(super) listed: bool,
    /// Bytes of the models that arrived since the queue last came to rest.
    finished: u64,
    /// How many those were.
    arrived: usize,
}

pub(super) struct Active {
    pub(super) wanted: Wanted,
    pub(super) progress: Progress,
    pub(super) cancel: Cancel,
    /// The file is in place and being added to the list.
    pub(super) adding: bool,
    /// The user took it out: what arrived is to be deleted once the download has stopped.
    pub(super) discard: bool,
}

pub(super) struct Item {
    pub(super) wanted: Wanted,
    pub(super) state: State,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum State {
    Waiting,
    Paused,
    /// Why the last attempt failed.
    Failed(SharedString),
    /// What arrived of it is being deleted; it cannot start until that is over.
    Removing,
}

impl State {
    fn stopped(&self) -> bool {
        matches!(self, State::Paused | State::Failed(_))
    }
}

impl Queue {
    pub(super) fn active(&self, wanted: &Wanted) -> Option<&Active> {
        self.active.as_ref().filter(|a| a.wanted.same_model(wanted))
    }

    fn place(&self, wanted: &Wanted) -> Option<usize> {
        self.items.iter().position(|i| i.wanted.same_model(wanted))
    }

    pub(super) fn state(&self, wanted: &Wanted) -> Option<&State> {
        self.place(wanted).map(|ix| &self.items[ix].state)
    }

    /// Puts `wanted` in the queue, or back in its place if it was stopped. Returns whether
    /// that changed anything.
    pub(super) fn ask(&mut self, wanted: Wanted) -> bool {
        if self.active(&wanted).is_some() {
            return false;
        }
        match self.place(&wanted) {
            Some(ix) if self.items[ix].state.stopped() => self.items[ix].state = State::Waiting,
            Some(_) => return false,
            None => self.items.push(Item {
                wanted,
                state: State::Waiting,
            }),
        }
        true
    }

    /// Takes the next model to fetch out of the queue, if nothing is being fetched. `None`
    /// with nothing active means the queue came to rest.
    pub(super) fn next(&mut self) -> Option<Wanted> {
        if self.active.is_some() {
            return None;
        }
        let next = self.items.iter().position(|i| i.state == State::Waiting);
        if next.is_none() {
            self.finished = 0;
            self.arrived = 0;
        }
        next.map(|ix| self.items.remove(ix).wanted)
    }

    /// The active download is over and its model is in the list. Returns whether it was the
    /// only one since the queue last came to rest.
    pub(super) fn arrived(&mut self) -> bool {
        if let Some(active) = self.active.take() {
            self.finished = self.finished.saturating_add(active.progress.total);
            self.arrived += 1;
        }
        self.arrived == 1 && self.waiting() == 0
    }

    /// The active download stopped early. It keeps its place at the front.
    pub(super) fn stopped(&mut self, state: State) {
        if let Some(active) = self.active.take() {
            let wanted = active.wanted;
            self.items.insert(0, Item { wanted, state });
        }
    }

    /// Changes the state of a model in the queue.
    pub(super) fn set(&mut self, wanted: &Wanted, state: State) {
        match self.place(wanted) {
            Some(ix) => self.items[ix].state = state,
            None => self.items.push(Item {
                wanted: wanted.clone(),
                state,
            }),
        }
    }

    pub(super) fn remove(&mut self, wanted: &Wanted) {
        if let Some(ix) = self.place(wanted) {
            self.items.remove(ix);
        }
    }

    pub(super) fn pause_waiting(&mut self) {
        for item in &mut self.items {
            if item.state == State::Waiting {
                item.state = State::Paused;
            }
        }
    }

    pub(super) fn resume_stopped(&mut self) {
        for item in &mut self.items {
            if item.state.stopped() {
                item.state = State::Waiting;
            }
        }
    }

    /// How many models are fetched before `wanted`, which waits.
    pub(super) fn ahead_of(&self, wanted: &Wanted) -> usize {
        let before = self.items[..self.place(wanted).unwrap_or(0)]
            .iter()
            .filter(|i| i.state == State::Waiting)
            .count();
        before + usize::from(self.active.is_some())
    }

    pub(super) fn waiting(&self) -> usize {
        let waits = |i: &&Item| i.state == State::Waiting;
        self.items.iter().filter(waits).count()
    }

    pub(super) fn paused_or_failed(&self) -> usize {
        self.items.iter().filter(|i| i.state.stopped()).count()
    }

    /// The models the queue will fetch without being asked again.
    pub(super) fn going(&self) -> impl Iterator<Item = &Wanted> {
        let waiting = self.items.iter().filter(|i| i.state == State::Waiting);
        let active = self.active.iter().map(|a| &a.wanted);
        active.chain(waiting.map(|i| &i.wanted))
    }

    /// Everything in the queue but `wanted`.
    pub(super) fn others<'a>(&'a self, wanted: &'a Wanted) -> impl Iterator<Item = &'a Wanted> {
        let active = self.active.iter().map(|a| &a.wanted);
        active
            .chain(self.items.iter().map(|i| &i.wanted))
            .filter(|w| !w.same_model(wanted))
    }

    /// How much of the whole queue has arrived, in percent, while something is fetched.
    pub(super) fn percent(&self) -> Option<u8> {
        let p = self.active.as_ref()?.progress;
        let waiting = self
            .items
            .iter()
            .filter(|i| i.state == State::Waiting)
            .map(|i| i.wanted.size())
            .fold(0, u64::saturating_add);
        let total = self.finished.saturating_add(p.total);
        Some(percent(Progress {
            done: self.finished.saturating_add(p.done),
            total: total.saturating_add(waiting),
        }))
    }
}

pub(super) fn percent(p: Progress) -> u8 {
    let percent = u128::from(p.done) * 100 / u128::from(p.total.max(1));
    percent.min(100) as u8
}

#[cfg(test)]
mod tests {
    use runtime::{PICKS, Source};

    use super::*;

    fn begin(queue: &mut Queue, done: u64) -> Option<Wanted> {
        let wanted = queue.next()?;
        queue.active = Some(Active {
            progress: Progress {
                done,
                total: wanted.size(),
            },
            wanted: wanted.clone(),
            cancel: Cancel::new(),
            adding: false,
            discard: false,
        });
        Some(wanted)
    }

    fn found(path: &str, size: u64) -> Wanted {
        Wanted::Found {
            first: Box::new(Source {
                path: path.into(),
                size,
                ..PICKS[0].source()
            }),
            rest: Vec::new(),
            name: path.into(),
            projector: None,
        }
    }

    #[test]
    fn models_are_fetched_one_at_a_time_in_the_order_asked_for() {
        let mut queue = Queue::default();
        let [a, b, c] = ["a.gguf", "b.gguf", "c.gguf"].map(|p| found(p, 100));
        for wanted in [&a, &b, &c] {
            assert!(queue.ask(wanted.clone()));
        }
        assert!(!queue.ask(b.clone()), "it is in the queue already");
        assert_eq!(begin(&mut queue, 0).as_ref(), Some(&a));
        assert!(!queue.ask(a.clone()), "it is being fetched");
        assert_eq!(queue.next(), None, "one at a time");
        assert_eq!((queue.ahead_of(&b), queue.ahead_of(&c)), (1, 2));

        assert!(!queue.arrived(), "others wait");
        assert_eq!(begin(&mut queue, 0).as_ref(), Some(&b));
        // Paused, it lets the next one go and keeps its place.
        queue.stopped(State::Paused);
        assert_eq!(begin(&mut queue, 0).as_ref(), Some(&c));
        assert!(queue.ask(b.clone()));
        assert!(queue.ask(a.clone()));
        assert_eq!((queue.ahead_of(&b), queue.ahead_of(&a)), (1, 2));
        queue.arrived();
        assert_eq!(begin(&mut queue, 0).as_ref(), Some(&b));
    }

    #[test]
    fn what_was_paused_failed_or_taken_out_does_not_start_by_itself() {
        let mut queue = Queue::default();
        let [a, b, c] = ["a.gguf", "b.gguf", "c.gguf"].map(|p| found(p, 100));
        for wanted in [&a, &b, &c] {
            queue.ask(wanted.clone());
        }
        begin(&mut queue, 0);
        queue.set(&b, State::Paused);
        queue.remove(&c);
        queue.stopped(State::Failed("no network".into()));
        assert_eq!(queue.next(), None);
        assert_eq!((queue.waiting(), queue.paused_or_failed()), (0, 2));
        queue.resume_stopped();
        assert_eq!(begin(&mut queue, 0).as_ref(), Some(&a));
        queue.pause_waiting();
        assert_eq!(queue.state(&b), Some(&State::Paused));

        // While its files are deleted it can neither start nor be asked for.
        queue.set(&c, State::Removing);
        assert!(!queue.ask(c.clone()));
        queue.resume_stopped();
        assert_eq!(queue.state(&c), Some(&State::Removing));
        assert_eq!(queue.going().count(), 2);
        assert_eq!(queue.others(&c).count(), 2);
    }

    #[test]
    fn a_pick_found_in_discover_is_the_same_model() {
        let mut queue = Queue::default();
        let mut source = PICKS[0].source();
        source.revision = "another".into();
        let same = Wanted::Found {
            first: Box::new(source),
            rest: Vec::new(),
            name: String::new(),
            projector: None,
        };
        assert!(queue.ask(Wanted::Pick(0)));
        assert!(!queue.ask(same.clone()));
        begin(&mut queue, 0);
        assert!(queue.active(&same).is_some());
        assert!(!queue.ask(same));
    }

    #[test]
    fn progress_is_of_the_whole_queue_until_it_rests() {
        let mut queue = Queue::default();
        let (a, b) = (found("a.gguf", 100), found("b.gguf", 300));
        assert_eq!(queue.percent(), None);
        queue.ask(a.clone());
        begin(&mut queue, 50);
        assert_eq!(queue.percent(), Some(50));
        queue.ask(b);
        assert_eq!(queue.percent(), Some(12));
        assert!(!queue.arrived());
        begin(&mut queue, 0);
        assert_eq!(queue.percent(), Some(25), "it does not start over");
        assert!(!queue.arrived(), "it was not the only one");
        assert_eq!(queue.next(), None);
        // The next queue starts from nothing.
        queue.ask(a);
        begin(&mut queue, 0);
        assert_eq!(queue.percent(), Some(0));
        assert!(queue.arrived());
        // Sizes come from the network and may be anything.
        queue.next();
        queue.ask(found("x.gguf", u64::MAX));
        queue.ask(found("y.gguf", u64::MAX));
        begin(&mut queue, u64::MAX);
        assert_eq!(queue.percent(), Some(100));
        assert_eq!(percent(Progress { done: 0, total: 0 }), 0);
    }
}
