//! Hugging Face, as Discover uses it (docs/adr/0010-discover.md): searching for GGUF
//! models, reading a repository's files at one commit, and fetching the start of a file for
//! the memory planner. Everything Hugging Face sends is capped before it is read, and names
//! are checked before they become part of a URL or a path.

mod names;
mod time;

use std::collections::BTreeMap;
use std::future::Future;

use net::{Cancel, Fetch, FetchError, Net};
use serde::Deserialize;

pub use names::{Quality, RepoId, file_name, params_in_name, quality, quant};

const API: &str = "https://huggingface.co/api/models";
/// Results per search at first; "Show more" asks for this many more each time, up to
/// [`MAX_RESULTS`].
pub const PAGE: usize = 50;
pub const MAX_RESULTS: usize = 200;
/// Hugging Face's own parameter count covers one file of the repository, sometimes the
/// vision projector; below this it is that, not the model.
const MIN_PARAMS: u64 = 100_000_000;
const SEARCH_MAX: usize = 4 * 1024 * 1024;
const INFO_MAX: usize = 256 * 1024;
const WHOAMI_MAX: usize = 64 * 1024;
const NAME_MAX: usize = 96;
const TREE_MAX: usize = 2 * 1024 * 1024;
const TREE_ENTRIES: usize = 1000;
/// A repository lists a handful of projectors at most; more is not a repository to trust.
const MAX_PROJECTORS: usize = 16;
/// Smaller files are not models: test files, vocabularies, adapters.
const MIN_MODEL_BYTES: u64 = 16 * 1024 * 1024;
/// Most headers fit; long vocabularies need more, up to the reader's own limit.
const HEADER_FIRST: usize = 8 * 1024 * 1024;
const HEADER_LATER_PART: usize = 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum HubError {
    #[error(transparent)]
    Fetch(#[from] FetchError),
    #[error("Hugging Face sent an answer the app could not read")]
    Unreadable,
    #[error("Hugging Face has no such model")]
    NotFound,
    #[error("Hugging Face did not accept the token")]
    Refused,
}

/// A search result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub id: RepoId,
    pub downloads: u64,
    pub likes: u64,
    pub license: Option<String>,
    /// Parameters, as the repository's name gives them or else as Hugging Face counts them;
    /// for the size shown and the size filter, never for the verdict.
    pub params: Option<u64>,
    /// The architecture of the file Hugging Face read, such as `qwen3`.
    pub architecture: Option<String>,
    /// The model this is another version of, as its author states it.
    pub original: Option<String>,
    /// What the model is marked as.
    pub kinds: Vec<Kind>,
    /// Needs a Hugging Face account and the author's approval.
    pub gated: bool,
    /// When the repository was created and last changed, in seconds since 1970.
    pub created: Option<i64>,
    pub updated: Option<i64>,
}

/// The answer to a search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub hits: Vec<Hit>,
    /// Hugging Face has more than was asked for.
    pub more: bool,
}

/// The order of results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    #[default]
    Downloads,
    Trending,
    Likes,
    /// Created most recently.
    Newest,
}

impl Sort {
    pub const ALL: [Sort; 4] = [Sort::Downloads, Sort::Trending, Sort::Likes, Sort::Newest];

    fn param(self) -> &'static str {
        match self {
            Sort::Downloads => "downloads",
            Sort::Trending => "trendingScore",
            Sort::Likes => "likes",
            Sort::Newest => "createdAt",
        }
    }

    /// A stable name, for remembering the choice.
    pub fn key(self) -> &'static str {
        match self {
            Sort::Downloads => "downloads",
            Sort::Trending => "trending",
            Sort::Likes => "likes",
            Sort::Newest => "newest",
        }
    }

    pub fn from_key(key: &str) -> Option<Sort> {
        Sort::ALL.into_iter().find(|s| s.key() == key)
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

    /// A stable name, for remembering the choice.
    pub fn key(self) -> &'static str {
        match self {
            Kind::Uncensored => "uncensored",
            Kind::Coding => "coding",
            Kind::Reasoning => "reasoning",
            Kind::Vision => "vision",
            Kind::Roleplay => "roleplay",
        }
    }

    pub fn from_key(key: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.key() == key)
    }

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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    /// Words in the repository name; blank for all.
    pub text: String,
    pub sort: Sort,
    /// Results must be marked as all of these.
    pub kinds: Vec<Kind>,
    /// How many results to ask for, from [`PAGE`] to [`MAX_RESULTS`].
    pub limit: usize,
}

impl Default for Query {
    fn default() -> Self {
        Self {
            text: String::new(),
            sort: Sort::default(),
            kinds: Vec::new(),
            limit: PAGE,
        }
    }
}

impl Query {
    fn limit(&self) -> usize {
        self.limit.clamp(1, MAX_RESULTS)
    }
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
    /// The versions of the model it holds, largest first.
    pub versions: Vec<Version>,
    /// Model files whose hash Hugging Face hides, as it does in a gated repository from an
    /// account that may not download it: without the hash a download cannot be pinned.
    pub hidden: usize,
    /// Projectors, the files that let a model read images (ADR 0014).
    pub projectors: Vec<RemoteFile>,
}

impl Repo {
    /// The projector to download with `version`: one in the same folder, as the app looks for
    /// it there, F16 first (see [`gguf::projector_preference`]).
    pub fn projector_for(&self, version: &Version) -> Option<&RemoteFile> {
        let folder = |path: &str| path.rsplit_once('/').map_or("", |(dir, _)| dir).to_owned();
        let here = folder(version.path());
        self.projectors
            .iter()
            .filter(|p| folder(&p.path) == here)
            .min_by(|a, b| {
                (gguf::projector_preference(a.name()), a.size, &a.path).cmp(&(
                    gguf::projector_preference(b.name()),
                    b.size,
                    &b.path,
                ))
            })
    }
}

/// One version of a model, usually compressed: one file, or the parts it is split into
/// (ADR 0025).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    /// Never empty; the first part first.
    files: Vec<RemoteFile>,
}

impl Version {
    pub fn files(&self) -> &[RemoteFile] {
        &self.files
    }

    /// The path of the file llama.cpp is given: the only one, or the first part.
    pub fn path(&self) -> &str {
        &self.files[0].path
    }

    pub fn name(&self) -> &str {
        self.files[0].name()
    }

    /// All the parts together.
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

impl From<RemoteFile> for Version {
    fn from(file: RemoteFile) -> Self {
        Self { files: vec![file] }
    }
}

/// A file at one commit, with the size and SHA-256 Hugging Face lists for it.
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
) -> impl Future<Output = Result<Found, HubError>> + use<> {
    let urls = search_urls(query);
    let answers: Vec<_> = urls
        .into_iter()
        .map(|url| fetch(net, url, SEARCH_MAX, cancel))
        .collect();
    let query = query.clone();
    async move {
        let mut hits = Vec::new();
        let mut more = false;
        for answer in answers {
            let page = parse_search(&answer.await?, query.limit())?;
            more |= page.more;
            hits.extend(page.hits);
        }
        Ok(Found {
            hits: merge(hits, &query),
            more: more && query.limit() < MAX_RESULTS,
        })
    }
}

fn search_urls(query: &Query) -> Vec<String> {
    let mut base = format!(
        "{API}?filter=gguf&sort={}&direction=-1&limit={}\
         &expand[]=gguf&expand[]=downloads&expand[]=likes&expand[]=tags&expand[]=pipeline_tag\
         &expand[]=gated&expand[]=createdAt&expand[]=lastModified",
        query.sort.param(),
        query.limit()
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
        Sort::Newest => hits.sort_by_key(|h| std::cmp::Reverse(h.created)),
        // Trending has no number in the answer; each request is in order already.
        Sort::Trending => {}
    }
    hits.truncate(query.limit());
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
        let Tree {
            versions,
            hidden,
            projectors,
        } = parse_tree(&tree)?;
        Ok(Repo {
            id,
            sha: info.sha,
            license: info.license,
            downloads: info.downloads,
            gated: info.gated,
            versions,
            hidden,
            projectors,
        })
    }
}

/// The versions a repository holds now, largest first: what a search result needs to
/// say whether it fits. A download is pinned by [`repo`] instead.
pub fn versions(
    net: &Net,
    id: &RepoId,
    cancel: &Cancel,
) -> impl Future<Output = Result<Vec<Version>, HubError>> + use<> {
    let url = format!("{API}/{id}/tree/main?recursive=true");
    let tree = fetch(net, url, TREE_MAX, cancel);
    async move { Ok(parse_tree(&tree.await?)?.versions) }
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
    // The tokenizer, which is most of a header, is in the first part only.
    let first = match gguf::Part::parse(file.name()) {
        Some(part) if part.number > 1 => HEADER_LATER_PART,
        _ => HEADER_FIRST,
    };
    let cancel = cancel.clone();
    async move {
        let max = usize::try_from(gguf::MAX_HEADER_BYTES).unwrap_or(usize::MAX);
        let mut want = first.min(max);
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
            } else if e.is_refused() {
                HubError::Refused
            } else {
                HubError::Fetch(e)
            }
        })
    }
}

/// The account the token set in `net` belongs to (ADR 0013).
pub fn whoami(
    net: &Net,
    cancel: &Cancel,
) -> impl Future<Output = Result<String, HubError>> + use<> {
    let answer = fetch(
        net,
        "https://huggingface.co/api/whoami-v2".to_owned(),
        WHOAMI_MAX,
        cancel,
    );
    async move { parse_whoami(&answer.await?) }
}

fn parse_whoami(bytes: &[u8]) -> Result<String, HubError> {
    #[derive(Deserialize)]
    struct Raw {
        name: String,
    }
    let raw: Raw = serde_json::from_slice(bytes).map_err(|_| HubError::Unreadable)?;
    let ok = !raw.name.is_empty()
        && raw.name.len() <= NAME_MAX
        && raw
            .name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    if ok {
        Ok(raw.name)
    } else {
        Err(HubError::Unreadable)
    }
}

fn license(tags: &[String]) -> Option<String> {
    tags.iter()
        .find_map(|t| t.strip_prefix("license:"))
        .filter(|l| !l.is_empty() && l.len() <= 64)
        .map(str::to_owned)
}

/// The model a repository says it holds other versions of. A merge names several, and is a
/// version of none.
fn original(tags: &[String]) -> Option<String> {
    let mut named = tags
        .iter()
        .filter_map(|t| t.strip_prefix("base_model:quantized:"));
    let first = named.next()?;
    (named.next().is_none() && RepoId::parse(first).is_some()).then(|| first.to_ascii_lowercase())
}

fn parse_search(bytes: &[u8], limit: usize) -> Result<Found, HubError> {
    #[derive(Deserialize)]
    struct Gguf {
        total: Option<u64>,
        architecture: Option<String>,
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
        #[serde(default)]
        gated: serde_json::Value,
        #[serde(rename = "createdAt")]
        created_at: Option<String>,
        #[serde(rename = "lastModified")]
        last_modified: Option<String>,
    }
    let entries: Vec<Entry> = serde_json::from_slice(bytes).map_err(|_| HubError::Unreadable)?;
    // Counted before the ones below are dropped.
    let more = entries.len() >= limit;
    let hits = entries
        .into_iter()
        .take(limit)
        .filter(|e| !e.private && chats(e.pipeline_tag.as_deref()) && !retrieval_only(&e.id))
        .filter_map(|e| {
            let id = RepoId::parse(&e.id)?;
            // Hugging Face counts one file of the repository, at times the vision
            // projector: the size the author put in the name is the better guide.
            let (counted, architecture) =
                e.gguf.map_or((None, None), |g| (g.total, g.architecture));
            let params = params_in_name(id.name()).or_else(|| counted.filter(|n| *n >= MIN_PARAMS));
            Some(Hit {
                id,
                downloads: e.downloads,
                likes: e.likes,
                license: license(&e.tags),
                params,
                architecture: architecture.filter(|a| a.len() <= NAME_MAX),
                original: original(&e.tags),
                kinds: Kind::of(&e.tags, e.pipeline_tag.as_deref()),
                gated: is_gated(&e.gated),
                created: e.created_at.as_deref().and_then(time::parse),
                updated: e.last_modified.as_deref().and_then(time::parse),
            })
        })
        .collect();
    Ok(Found { hits, more })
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

/// `false` when anyone may download; "auto" or "manual" when an account is needed.
fn is_gated(value: &serde_json::Value) -> bool {
    !matches!(
        value,
        serde_json::Value::Bool(false) | serde_json::Value::Null
    )
}

/// Embedding and reranking models turn text into numbers for search; they do not write.
/// Their repositories are often untagged, but say so in the name.
fn retrieval_only(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    id.contains("embedding") || id.contains("reranker")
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
        gated: raw.private || is_gated(&raw.gated),
        license: license(&raw.tags),
        downloads: raw.downloads,
    })
}

struct Tree {
    versions: Vec<Version>,
    hidden: usize,
    projectors: Vec<RemoteFile>,
}

fn parse_tree(bytes: &[u8]) -> Result<Tree, HubError> {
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
    let mut hidden = 0;
    let mut projectors = Vec::new();
    for entry in entries.into_iter().take(TREE_ENTRIES) {
        if entry.kind != "file" || !names::file_path_ok(&entry.path) {
            continue;
        }
        let Some(lfs) = entry.lfs else { continue };
        let name = file_name(&entry.path).to_ascii_lowercase();
        let projector = gguf::is_projector_name(&name);
        // Other projectors, importance matrices, helpers and adapters are GGUF files too,
        // but not models.
        if !projector
            && (name.contains("mmproj")
                || name.contains("imatrix")
                || gguf::is_addon_name(&entry.path))
        {
            continue;
        }
        let Some(sha256) = names::sha256(&lfs.oid) else {
            if !projector && !lfs.oid.is_empty() && lfs.oid.bytes().all(|b| b == b'*') {
                hidden += 1;
            }
            continue;
        };
        let file = RemoteFile {
            path: entry.path,
            size: lfs.size,
            sha256,
        };
        if !projector {
            files.push(file);
        } else if file.size > 0 && projectors.len() < MAX_PROJECTORS {
            projectors.push(file);
        }
    }
    Ok(Tree {
        versions: whole_versions(files),
        hidden,
        projectors,
    })
}

/// `files` as versions, largest first. A set of parts with one missing cannot run and is left
/// out, and so is anything too small to be a model.
fn whole_versions(files: Vec<RemoteFile>) -> Vec<Version> {
    let mut versions = Vec::new();
    // By the path of the first part; a path is listed once.
    let mut sets: BTreeMap<String, Vec<RemoteFile>> = BTreeMap::new();
    for file in files {
        let first = gguf::Part::parse(file.name()).map(|part| {
            let folder = &file.path[..file.path.len() - file.name().len()];
            folder.to_owned() + &gguf::part_name(part.stem, 1, part.of)
        });
        match first {
            Some(first) => sets.entry(first).or_default().push(file),
            None => versions.push(Version::from(file)),
        }
    }
    for mut files in sets.into_values() {
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let of = gguf::Part::parse(files[0].name()).map_or(0, |p| p.of);
        if files.len() as u32 == of {
            versions.push(Version { files });
        }
    }
    versions.retain(|m| m.size() >= MIN_MODEL_BYTES);
    versions.sort_by(|a, b| b.size().cmp(&a.size()).then_with(|| a.path().cmp(b.path())));
    versions
}

#[cfg(test)]
mod tests;
