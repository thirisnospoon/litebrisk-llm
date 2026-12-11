//! Hugging Face, as Discover uses it (docs/adr/0010-discover.md): searching for GGUF
//! models, reading a repository's files at one commit, and fetching the start of a file for
//! the memory planner. Everything Hugging Face sends is capped before it is read, and names
//! are checked before they become part of a URL or a path.

mod names;

use std::future::Future;

use net::{Cancel, Fetch, FetchError, Net};
use serde::Deserialize;

pub use names::{RepoId, file_name, quant};

const API: &str = "https://huggingface.co/api/models";
const SEARCH_LIMIT: usize = 50;
/// Hugging Face's own parameter count covers one file of the repository, sometimes the
/// vision projector; below this it is that, not the model.
const MIN_PARAMS: u64 = 100_000_000;
const SEARCH_MAX: usize = 1024 * 1024;
const INFO_MAX: usize = 256 * 1024;
const TREE_MAX: usize = 2 * 1024 * 1024;
const TREE_ENTRIES: usize = 1000;
/// Smaller files are not models: test files, vocabularies, adapters.
const MIN_MODEL_BYTES: u64 = 16 * 1024 * 1024;
/// Most headers fit; long vocabularies need more, up to the reader's own limit.
const HEADER_FIRST: usize = 8 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum HubError {
    #[error(transparent)]
    Fetch(#[from] FetchError),
    #[error("Hugging Face sent an answer the app could not read")]
    Unreadable,
    #[error("Hugging Face has no such model")]
    NotFound,
}

/// A search result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub id: RepoId,
    pub downloads: u64,
    pub likes: u64,
    pub license: Option<String>,
    /// Parameters, as Hugging Face counts them; for the size shown and the size filter,
    /// never for the verdict.
    pub params: Option<u64>,
    /// What the model is marked as.
    pub kinds: Vec<Kind>,
}

/// The order of results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    #[default]
    Downloads,
    Trending,
    Likes,
}

impl Sort {
    fn param(self) -> &'static str {
        match self {
            Sort::Downloads => "downloads",
            Sort::Trending => "trendingScore",
            Sort::Likes => "likes",
        }
    }
}

/// What a model is marked as on Hugging Face, by its author.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Refusals removed: tagged `uncensored` or `abliterated`.
    Uncensored,
    Coding,
    Reasoning,
    /// Reads images too.
    Vision,
    Roleplay,
}

impl Kind {
    pub const ALL: [Kind; 5] = [
        Kind::Uncensored,
        Kind::Coding,
        Kind::Reasoning,
        Kind::Vision,
        Kind::Roleplay,
    ];

    /// The tags that mark it; any one is enough.
    fn tags(self) -> &'static [&'static str] {
        match self {
            Kind::Uncensored => &["uncensored", "abliterated"],
            Kind::Coding => &["code"],
            Kind::Reasoning => &["reasoning"],
            Kind::Vision => &["image-text-to-text"],
            Kind::Roleplay => &["roleplay"],
        }
    }

    fn of(tags: &[String], pipeline: Option<&str>) -> Vec<Kind> {
        Kind::ALL
            .into_iter()
            .filter(|k| {
                k.tags()
                    .iter()
                    .any(|t| pipeline == Some(*t) || tags.iter().any(|have| have == t))
            })
            .collect()
    }
}

/// What to search for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    /// Words in the repository name; blank for all.
    pub text: String,
    pub sort: Sort,
    /// Results must be marked as all of these.
    pub kinds: Vec<Kind>,
}

/// A repository at one commit, with the model files the app can download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repo {
    pub id: RepoId,
    /// The commit every URL below is pinned to.
    pub sha: String,
    pub license: Option<String>,
    pub downloads: u64,
    /// Needs a Hugging Face account, which the app does not use.
    pub gated: bool,
    /// Single-file GGUF models, largest first.
    pub files: Vec<RemoteFile>,
    /// Models split into parts, which the app cannot download yet.
    pub split: usize,
}

/// A model file at one commit, with the size and SHA-256 Hugging Face lists for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFile {
    /// The path inside the repository, checked by [`names::file_path_ok`].
    pub path: String,
    pub size: u64,
    pub sha256: [u8; 32],
}

impl RemoteFile {
    pub fn name(&self) -> &str {
        file_name(&self.path)
    }

    /// The file at commit `sha` of `repo`.
    pub fn url(&self, repo: &RepoId, sha: &str) -> String {
        format!("https://huggingface.co/{repo}/resolve/{sha}/{}", self.path)
    }
}

/// GGUF models matching `query`. A kind marked by any of several tags takes one request
/// per tag, merged; Hugging Face's own filters all have to match.
pub fn search(
    net: &Net,
    query: &Query,
    cancel: &Cancel,
) -> impl Future<Output = Result<Vec<Hit>, HubError>> + use<> {
    let urls = search_urls(query);
    let answers: Vec<_> = urls
        .into_iter()
        .map(|url| fetch(net, url, SEARCH_MAX, cancel))
        .collect();
    let query = query.clone();
    async move {
        let mut hits = Vec::new();
        for answer in answers {
            hits.extend(parse_search(&answer.await?)?);
        }
        Ok(merge(hits, &query))
    }
}

fn search_urls(query: &Query) -> Vec<String> {
    let mut base = format!(
        "{API}?filter=gguf&sort={}&direction=-1&limit={SEARCH_LIMIT}\
         &expand[]=gguf&expand[]=downloads&expand[]=likes&expand[]=tags&expand[]=pipeline_tag",
        query.sort.param()
    );
    let text = query.text.trim();
    if !text.is_empty() {
        base.push_str("&search=");
        base.push_str(&names::encode(text));
    }
    // Hugging Face ANDs its filters; one kind with several tags becomes several requests.
    let mut urls = vec![base];
    for kind in &query.kinds {
        let mut next = Vec::new();
        for url in &urls {
            for tag in kind.tags() {
                let key = if *kind == Kind::Vision {
                    "pipeline_tag"
                } else {
                    "filter"
                };
                next.push(format!("{url}&{key}={tag}"));
            }
        }
        urls = next;
    }
    urls
}

/// One entry per repository, in the order asked for, with only what matches every kind.
fn merge(hits: Vec<Hit>, query: &Query) -> Vec<Hit> {
    let mut seen = std::collections::HashSet::new();
    let mut hits: Vec<Hit> = hits
        .into_iter()
        .filter(|h| query.kinds.iter().all(|k| h.kinds.contains(k)))
        .filter(|h| seen.insert(h.id.clone()))
        .collect();
    match query.sort {
        Sort::Downloads => hits.sort_by_key(|h| std::cmp::Reverse(h.downloads)),
        Sort::Likes => hits.sort_by_key(|h| std::cmp::Reverse(h.likes)),
        // Trending has no number in the answer; each request is in order already.
        Sort::Trending => {}
    }
    hits.truncate(SEARCH_LIMIT);
    hits
}

/// The repository's model files at its current commit.
pub fn repo(
    net: &Net,
    id: &RepoId,
    cancel: &Cancel,
) -> impl Future<Output = Result<Repo, HubError>> + use<> {
    let net = net.clone();
    let id = id.clone();
    let cancel = cancel.clone();
    async move {
        let info_url =
            format!("{API}/{id}?expand[]=sha&expand[]=gated&expand[]=tags&expand[]=downloads");
        let info = parse_info(&fetch(&net, info_url, INFO_MAX, &cancel).await?)?;
        let tree_url = format!("{API}/{id}/tree/{}?recursive=true", info.sha);
        let tree = fetch(&net, tree_url, TREE_MAX, &cancel).await?;
        let (files, split) = parse_tree(&tree)?;
        Ok(Repo {
            id,
            sha: info.sha,
            license: info.license,
            downloads: info.downloads,
            gated: info.gated,
            files,
            split,
        })
    }
}

/// The start of `file`: its whole GGUF header, which is all the memory planner reads.
/// Returns the bytes and the parsed header.
pub fn header(
    net: &Net,
    repo: &RepoId,
    sha: &str,
    file: &RemoteFile,
    cancel: &Cancel,
) -> impl Future<Output = Result<(Vec<u8>, gguf::Header), HeaderError>> + use<> {
    let net = net.clone();
    let url = file.url(repo, sha);
    let size = file.size;
    let cancel = cancel.clone();
    async move {
        let max = usize::try_from(gguf::MAX_HEADER_BYTES).unwrap_or(usize::MAX);
        let mut want = HEADER_FIRST.min(max);
        loop {
            let bytes = net
                .fetch(
                    Fetch {
                        url: url.clone(),
                        max_bytes: want,
                        first_bytes: Some(want),
                    },
                    &cancel,
                )
                .await
                .map_err(HubError::from)?;
            let short = (bytes.len() as u64) < size.min(want as u64);
            match gguf::Header::read(bytes.as_slice()) {
                Ok(header) => {
                    header.check_len(size).map_err(HeaderError::Gguf)?;
                    return Ok((bytes, header));
                }
                Err(gguf::Error::EndsInHeader) if !short && want < max => {
                    want = (want * 4).min(max);
                }
                Err(gguf::Error::EndsInHeader) if want >= max => {
                    return Err(HeaderError::Gguf(gguf::Error::HeaderTooLarge));
                }
                Err(error) => return Err(HeaderError::Gguf(error)),
            }
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum HeaderError {
    #[error(transparent)]
    Hub(#[from] HubError),
    #[error("{0}")]
    Gguf(gguf::Error),
}

fn fetch(
    net: &Net,
    url: String,
    max_bytes: usize,
    cancel: &Cancel,
) -> impl Future<Output = Result<Vec<u8>, HubError>> + use<> {
    let answer = net.fetch(
        Fetch {
            url,
            max_bytes,
            first_bytes: None,
        },
        cancel,
    );
    async move {
        answer.await.map_err(|e| {
            if e.is_not_found() {
                HubError::NotFound
            } else {
                HubError::Fetch(e)
            }
        })
    }
}

fn license(tags: &[String]) -> Option<String> {
    tags.iter()
        .find_map(|t| t.strip_prefix("license:"))
        .filter(|l| !l.is_empty() && l.len() <= 64)
        .map(str::to_owned)
}

fn parse_search(bytes: &[u8]) -> Result<Vec<Hit>, HubError> {
    #[derive(Deserialize)]
    struct Gguf {
        total: Option<u64>,
    }
    #[derive(Deserialize)]
    struct Entry {
        id: String,
        #[serde(default)]
        downloads: u64,
        #[serde(default)]
        likes: u64,
        #[serde(default)]
        tags: Vec<String>,
        #[serde(default)]
        private: bool,
        pipeline_tag: Option<String>,
        gguf: Option<Gguf>,
    }
    let entries: Vec<Entry> = serde_json::from_slice(bytes).map_err(|_| HubError::Unreadable)?;
    Ok(entries
        .into_iter()
        .take(SEARCH_LIMIT)
        .filter(|e| !e.private && chats(e.pipeline_tag.as_deref()))
        .filter_map(|e| {
            Some(Hit {
                id: RepoId::parse(&e.id)?,
                downloads: e.downloads,
                likes: e.likes,
                license: license(&e.tags),
                params: e.gguf.and_then(|g| g.total).filter(|n| *n >= MIN_PARAMS),
                kinds: Kind::of(&e.tags, e.pipeline_tag.as_deref()),
            })
        })
        .collect())
}

/// Whether a model of this kind answers in text, which is what the app runs. Image,
/// speech and embedding models come as GGUF too. Untagged ones are given the benefit of
/// the doubt: the planner and the runtime refuse what they cannot load.
fn chats(pipeline: Option<&str>) -> bool {
    matches!(
        pipeline,
        None | Some(
            "text-generation" | "image-text-to-text" | "conversational" | "text2text-generation"
        )
    )
}

struct Info {
    sha: String,
    gated: bool,
    license: Option<String>,
    downloads: u64,
}

fn parse_info(bytes: &[u8]) -> Result<Info, HubError> {
    #[derive(Deserialize)]
    struct Raw {
        sha: String,
        /// `false`, or "auto" / "manual" for repositories that need an account.
        #[serde(default)]
        gated: serde_json::Value,
        #[serde(default)]
        private: bool,
        #[serde(default)]
        disabled: bool,
        #[serde(default)]
        tags: Vec<String>,
        #[serde(default)]
        downloads: u64,
    }
    let raw: Raw = serde_json::from_slice(bytes).map_err(|_| HubError::Unreadable)?;
    if raw.sha.len() != 40 || !raw.sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(HubError::Unreadable);
    }
    if raw.disabled {
        return Err(HubError::NotFound);
    }
    Ok(Info {
        sha: raw.sha.to_ascii_lowercase(),
        gated: raw.private
            || !matches!(
                raw.gated,
                serde_json::Value::Bool(false) | serde_json::Value::Null
            ),
        license: license(&raw.tags),
        downloads: raw.downloads,
    })
}

fn parse_tree(bytes: &[u8]) -> Result<(Vec<RemoteFile>, usize), HubError> {
    #[derive(Deserialize)]
    struct Entry {
        #[serde(rename = "type")]
        kind: String,
        path: String,
        #[serde(default)]
        lfs: Option<Lfs>,
    }
    #[derive(Deserialize)]
    struct Lfs {
        oid: String,
        size: u64,
    }
    let entries: Vec<Entry> = serde_json::from_slice(bytes).map_err(|_| HubError::Unreadable)?;
    let mut files = Vec::new();
    let mut split = 0;
    for entry in entries.into_iter().take(TREE_ENTRIES) {
        if entry.kind != "file" || !names::file_path_ok(&entry.path) {
            continue;
        }
        let Some(lfs) = entry.lfs else { continue };
        let name = file_name(&entry.path).to_ascii_lowercase();
        if name.contains("mmproj") || lfs.size < MIN_MODEL_BYTES {
            continue;
        }
        if names::is_split(&name) {
            split += 1;
            continue;
        }
        let Some(sha256) = names::sha256(&lfs.oid) else {
            continue;
        };
        files.push(RemoteFile {
            path: entry.path,
            size: lfs.size,
            sha256,
        });
    }
    files.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    Ok((files, split))
}

#[cfg(test)]
mod tests;
