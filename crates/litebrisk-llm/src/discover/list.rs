//! Which search results are listed (docs/adr/0025-models-in-parts-and-search-that-fits.md):
//! those that can run on this computer, one row per model. The others are counted with the
//! reason. File sizes are asked for only for the rows on the page.

use std::collections::{HashMap, HashSet};

use domain::fit::Memory;
use hub::{Hit, Kind, RepoId, Version};
use runtime::Support;

use super::{Size, suggest};

/// Rows at first; Show more adds as many.
pub(super) const ROWS: usize = 15;
/// File lists asked for at the same time.
const AT_ONCE: usize = 6;
/// Repositories remembered before the oldest search's are forgotten.
const REMEMBERED: usize = 2000;
/// Less than any quantization keeps per weight: a model too large at this is too large.
const LEAST_BITS_PER_WEIGHT: f64 = 1.5;

/// What is known about a repository's files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Check {
    Asked,
    Known(Vec<Weight>),
    /// The file list could not be read.
    Failed,
}

/// One version of a model, as far as the list needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Weight {
    pub(super) quant: Option<String>,
    pub(super) size: u64,
}

impl Weight {
    pub(super) fn of(version: &Version) -> Self {
        Self {
            quant: hub::quant(version.name()).map(str::to_owned),
            size: version.size(),
        }
    }
}

/// Why a result is not listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Skip {
    TooLarge,
    Unsupported,
    OtherUse,
    NoFiles,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Row {
    pub(super) hit: usize,
    /// Other uploads of the same model.
    pub(super) more: Vec<usize>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Listing {
    pub(super) rows: Vec<Row>,
    pub(super) skipped: Vec<(usize, Skip)>,
    /// Results whose files have to be asked about, the first first.
    ask: Vec<usize>,
    /// Rows further down wait for an answer.
    pub(super) waiting: bool,
}

/// What the page shows of the results, and what it knows about them.
pub(super) struct List {
    checks: HashMap<RepoId, Check>,
    /// How many rows the page has.
    pub(super) rows: usize,
    /// Rows showing the other uploads of their model.
    pub(super) open: HashSet<RepoId>,
    pub(super) show_skipped: bool,
}

impl Default for List {
    fn default() -> Self {
        Self {
            checks: HashMap::new(),
            rows: ROWS,
            open: HashSet::new(),
            show_skipped: false,
        }
    }
}

impl List {
    /// Back to the first page. What is known about repositories stays.
    pub(super) fn restart(&mut self) {
        self.rows = ROWS;
        self.open.clear();
        self.show_skipped = false;
        if self.checks.len() > REMEMBERED {
            self.checks.clear();
        }
    }

    /// Requests were cancelled: what they asked is not known.
    pub(super) fn forget_asked(&mut self) {
        self.checks.retain(|_, c| *c != Check::Asked);
    }

    pub(super) fn answered(&mut self, id: RepoId, check: Check) {
        self.checks.insert(id, check);
    }

    pub(super) fn known(&self, id: &RepoId) -> Option<&[Weight]> {
        match self.checks.get(id) {
            Some(Check::Known(weights)) => Some(weights),
            _ => None,
        }
    }

    /// The repositories to ask about now, marked as asked.
    pub(super) fn take_asks(&mut self, hits: &[Hit], listing: &Listing) -> Vec<RepoId> {
        let running = self.checks.values().filter(|c| **c == Check::Asked).count();
        let ids: Vec<RepoId> = listing
            .ask
            .iter()
            .take(AT_ONCE.saturating_sub(running))
            .map(|&ix| hits[ix].id.clone())
            .collect();
        for id in &ids {
            self.checks.insert(id.clone(), Check::Asked);
        }
        ids
    }

    /// The rows for `hits`. A row is listed once every one above it is settled, so rows
    /// never move.
    pub(super) fn listing(&self, hits: &[Hit], size: Size, memory: Option<Memory>) -> Listing {
        let mut listing = Listing::default();
        let mut groups: Vec<Vec<usize>> = Vec::new();
        let mut group_of: HashMap<(String, bool), usize> = HashMap::new();
        for (ix, hit) in hits
            .iter()
            .enumerate()
            .filter(|(_, h)| size.holds(h.params))
        {
            if let Some(why) = skip_unasked(hit, memory) {
                listing.skipped.push((ix, why));
                continue;
            }
            // An uncensored version is not the model its author made it from.
            let key = (
                hit.original
                    .clone()
                    .unwrap_or_else(|| hit.id.to_string().to_lowercase()),
                hit.kinds.contains(&Kind::Uncensored),
            );
            let group = *group_of.entry(key).or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
            groups[group].push(ix);
        }
        let mut settled = 0;
        for group in &groups {
            if settled == self.rows {
                break;
            }
            let mut members = group.iter().copied();
            let Some(first) = self.first_that_runs(&mut members, hits, memory, &mut listing) else {
                continue;
            };
            settled += 1;
            // Still waiting for an answer about this row or one above it.
            let Some(hit) = first.filter(|_| !listing.waiting) else {
                listing.waiting = true;
                continue;
            };
            let more = if self.open.contains(&hits[hit].id) {
                members
                    .filter(|&ix| match self.verdict(&hits[ix], memory) {
                        Ok(true) => true,
                        Ok(false) => {
                            self.ask(ix, hits, &mut listing);
                            true
                        }
                        Err(why) => {
                            listing.skipped.push((ix, why));
                            false
                        }
                    })
                    .collect()
            } else {
                members.collect()
            };
            listing.rows.push(Row { hit, more });
        }
        listing
    }

    /// The first of `members` that can run: `Some(None)` while that is not known, `None`
    /// when none of them can.
    fn first_that_runs(
        &self,
        members: &mut impl Iterator<Item = usize>,
        hits: &[Hit],
        memory: Option<Memory>,
        listing: &mut Listing,
    ) -> Option<Option<usize>> {
        for ix in members {
            match self.verdict(&hits[ix], memory) {
                Ok(true) => return Some(Some(ix)),
                Ok(false) => {
                    self.ask(ix, hits, listing);
                    return Some(None);
                }
                Err(why) => listing.skipped.push((ix, why)),
            }
        }
        None
    }

    fn ask(&self, ix: usize, hits: &[Hit], listing: &mut Listing) {
        if !self.checks.contains_key(&hits[ix].id) {
            listing.ask.push(ix);
        }
    }

    /// Whether `hit` can be listed: `Ok(false)` while its files are not known.
    fn verdict(&self, hit: &Hit, memory: Option<Memory>) -> Result<bool, Skip> {
        match self.checks.get(&hit.id) {
            None | Some(Check::Asked) => Ok(false),
            Some(Check::Failed) => Ok(true),
            // Its files are hidden until the author approves the account.
            Some(Check::Known(weights)) if weights.is_empty() && hit.gated => Ok(true),
            Some(Check::Known(weights)) => {
                let least = weights.iter().map(|w| w.size).min().ok_or(Skip::NoFiles)?;
                if memory.is_some_and(|m| least > m.room()) {
                    Err(Skip::TooLarge)
                } else {
                    Ok(true)
                }
            }
        }
    }
}

/// Why `hit` cannot run, as far as the search answer alone tells.
fn skip_unasked(hit: &Hit, memory: Option<Memory>) -> Option<Skip> {
    match hit.architecture.as_deref().map(runtime::support) {
        Some(Support::Unknown) => return Some(Skip::Unsupported),
        Some(Support::OtherUse) => return Some(Skip::OtherUse),
        Some(Support::Chats) | None => {}
    }
    let least = hit.params? as f64 * LEAST_BITS_PER_WEIGHT / 8.;
    (least > memory?.room() as f64).then_some(Skip::TooLarge)
}

/// The version to name in a row: the one its page would suggest.
pub(super) fn offered(weights: &[Weight], memory: Option<Memory>) -> Option<&Weight> {
    suggest(weights.iter().map(|w| (w.quant.as_deref(), w.size)), memory).map(|ix| &weights[ix])
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;
    const MEMORY: Option<Memory> = Some(Memory {
        total: 28 * GB,
        available: 20 * GB,
        limit: 20 * GB,
        discrete_gpu: None,
    });

    fn hit(name: &str, architecture: &str, original: Option<&str>) -> Hit {
        Hit {
            id: RepoId::parse(&format!("a/{name}")).unwrap(),
            downloads: 0,
            likes: 0,
            license: None,
            params: None,
            architecture: Some(architecture.to_owned()),
            original: original.map(str::to_owned),
            kinds: Vec::new(),
            gated: false,
            created: None,
            updated: None,
        }
    }

    fn know(list: &mut List, hit: &Hit, sizes: &[u64]) {
        let weights = sizes
            .iter()
            .map(|gb| Weight {
                quant: None,
                size: gb * GB,
            })
            .collect();
        list.answered(hit.id.clone(), Check::Known(weights));
    }

    fn rows(listing: &Listing) -> Vec<(usize, &[usize])> {
        listing
            .rows
            .iter()
            .map(|r| (r.hit, r.more.as_slice()))
            .collect()
    }

    #[test]
    fn what_cannot_run_is_left_out_with_the_reason() {
        let mut huge = hit("huge", "qwen3", None);
        huge.params = Some(200_000_000_000);
        let hits = [
            hit("odd", "sdxl", None),
            hit("voice", "kokoro", None),
            huge,
            hit("large", "qwen3", None),
            hit("empty", "qwen3", None),
            hit("good", "qwen3", None),
        ];
        let mut list = List::default();
        // Only what the search answer does not settle is asked about.
        let first = list.listing(&hits, Size::Any, MEMORY);
        assert_eq!(first.ask, [3, 4, 5]);
        assert!(first.rows.is_empty() && first.waiting);
        know(&mut list, &hits[3], &[60, 30]);
        know(&mut list, &hits[4], &[]);
        know(&mut list, &hits[5], &[60, 9]);
        let listing = list.listing(&hits, Size::Any, MEMORY);
        assert_eq!(rows(&listing), [(5, &[][..])]);
        assert!(!listing.waiting);
        assert_eq!(
            listing.skipped,
            [
                (0, Skip::Unsupported),
                (1, Skip::OtherUse),
                (2, Skip::TooLarge),
                (3, Skip::TooLarge),
                (4, Skip::NoFiles),
            ]
        );
        // With the memory unknown nothing is too large.
        assert_eq!(list.listing(&hits, Size::Any, None).skipped.len(), 3);
    }

    #[test]
    fn a_row_waits_for_the_ones_above_it() {
        let hits = [hit("one", "qwen3", None), hit("two", "qwen3", None)];
        let mut list = List::default();
        know(&mut list, &hits[1], &[5]);
        let listing = list.listing(&hits, Size::Any, MEMORY);
        assert!(listing.rows.is_empty() && listing.waiting);
        // A list of files that cannot be read does not hold the page up.
        list.answered(hits[0].id.clone(), Check::Failed);
        let listing = list.listing(&hits, Size::Any, MEMORY);
        assert_eq!(rows(&listing), [(0, &[][..]), (1, &[][..])]);
    }

    #[test]
    fn uploads_of_one_model_are_one_row() {
        let mut free = hit("free", "qwen3", Some("q/q3"));
        free.kinds = vec![Kind::Uncensored];
        let hits = [
            hit("big", "qwen3", Some("q/q3")),
            free,
            hit("small", "qwen3", Some("q/q3")),
            hit("third", "qwen3", Some("q/q3")),
        ];
        let mut list = List::default();
        know(&mut list, &hits[0], &[50]);
        know(&mut list, &hits[1], &[5]);
        know(&mut list, &hits[2], &[5]);
        let listing = list.listing(&hits, Size::Any, MEMORY);
        assert_eq!(rows(&listing), [(2, &[3][..]), (1, &[][..])]);
        assert!(listing.ask.is_empty(), "the others are asked when opened");
        list.open.insert(hits[2].id.clone());
        assert_eq!(list.listing(&hits, Size::Any, MEMORY).ask, [3]);
        know(&mut list, &hits[3], &[50]);
        let listing = list.listing(&hits, Size::Any, MEMORY);
        assert_eq!(rows(&listing)[0], (2, &[][..]));
    }

    #[test]
    fn only_a_page_of_results_is_asked_about_and_a_few_at_once() {
        let hits: Vec<Hit> = (0..40)
            .map(|n| hit(&format!("m{n}"), "qwen3", None))
            .collect();
        let mut list = List::default();
        let listing = list.listing(&hits, Size::Any, MEMORY);
        assert_eq!(listing.ask.len(), ROWS);
        assert_eq!(list.take_asks(&hits, &listing).len(), AT_ONCE);
        let listing = list.listing(&hits, Size::Any, MEMORY);
        assert!(list.take_asks(&hits, &listing).is_empty());
        list.forget_asked();
        let listing = list.listing(&hits, Size::Any, MEMORY);
        assert_eq!(listing.ask.len(), ROWS);
    }

    #[test]
    fn a_repository_that_needs_approval_is_listed_without_a_size() {
        let mut gated = hit("gated", "qwen3", None);
        gated.gated = true;
        let hits = [gated];
        let mut list = List::default();
        know(&mut list, &hits[0], &[]);
        assert_eq!(
            rows(&list.listing(&hits, Size::Any, MEMORY)),
            [(0, &[][..])]
        );
    }
}
