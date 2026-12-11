use super::*;
use crate::names::{encode, file_path_ok, is_split};

#[test]
fn search_results_keep_valid_public_repositories() {
    let hits = parse_search(include_bytes!("search-sample.json")).unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].id.to_string(), "unsloth/Qwen3.8-27B-GGUF");
    assert_eq!(hits[0].license.as_deref(), Some("apache-2.0"));
    assert!(hits[0].downloads > 0);

    let odd = br#"[{"id":"../etc/x","downloads":1},{"id":"a/b","private":true},{"id":"ok/fine"}]"#;
    let ids: Vec<_> = parse_search(odd)
        .unwrap()
        .into_iter()
        .map(|h| h.id.to_string())
        .collect();
    assert_eq!(ids, ["ok/fine"]);
    assert!(matches!(
        parse_search(b"{\"error\":1}"),
        Err(HubError::Unreadable)
    ));
}

#[test]
fn the_tree_lists_single_file_models_with_their_hashes() {
    let (files, split) = parse_tree(include_bytes!("tree-sample.json")).unwrap();
    assert_eq!(split, 0);
    let names: Vec<_> = files.iter().map(RemoteFile::name).collect();
    assert_eq!(
        names,
        [
            "Qwen3.8-27B-Q8_0.gguf",
            "Qwen3.8-27B-Q4_1.gguf",
            "Qwen3.8-27B-Q4_0.gguf"
        ]
    );
    assert_eq!(files[2].size, 16_056_478_688);
    assert_eq!(files[2].sha256[..2], [0xed, 0xe1]);
    let repo = RepoId::parse("unsloth/Qwen3.8-27B-GGUF").unwrap();
    assert_eq!(
        files[2].url(&repo, "4af51b3542f775b0a8e4b310bfb3f17e01c306c9"),
        "https://huggingface.co/unsloth/Qwen3.8-27B-GGUF/resolve/\
         4af51b3542f775b0a8e4b310bfb3f17e01c306c9/Qwen3.8-27B-Q4_0.gguf"
    );
}

#[test]
fn parts_projectors_small_files_and_odd_paths_are_left_out() {
    let lfs = |size: u64| format!(r#"{{"oid":"{}","size":{size}}}"#, "ab".repeat(32));
    let big = 1u64 << 30;
    let tree = format!(
        r#"[
        {{"type":"file","path":"m-00001-of-00002.gguf","lfs":{a}}},
        {{"type":"file","path":"m-00002-of-00002.gguf","lfs":{a}}},
        {{"type":"file","path":"mmproj-F16.gguf","lfs":{a}}},
        {{"type":"file","path":"tiny.gguf","lfs":{small}}},
        {{"type":"file","path":"../evil.gguf","lfs":{a}}},
        {{"type":"file","path":"sub dir/evil.gguf","lfs":{a}}},
        {{"type":"file","path":"README.md","lfs":{a}}},
        {{"type":"file","path":"no-lfs.gguf"}},
        {{"type":"file","path":"Q4/model-Q4_K_M.gguf","lfs":{a}}}
        ]"#,
        a = lfs(big),
        small = lfs(1000)
    );
    let (files, split) = parse_tree(tree.as_bytes()).unwrap();
    assert_eq!(split, 2);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "Q4/model-Q4_K_M.gguf");
    assert_eq!(files[0].name(), "model-Q4_K_M.gguf");
}

#[test]
fn info_needs_a_commit_and_marks_gated_repositories() {
    let sha = "4af51b3542f775b0a8e4b310bfb3f17e01c306c9";
    let open = format!(r#"{{"sha":"{sha}","gated":false,"tags":["license:mit"]}}"#);
    let info = parse_info(open.as_bytes()).unwrap();
    assert!(!info.gated);
    assert_eq!(info.license.as_deref(), Some("mit"));
    let gated = format!(r#"{{"sha":"{sha}","gated":"manual"}}"#);
    assert!(parse_info(gated.as_bytes()).unwrap().gated);
    assert!(matches!(
        parse_info(br#"{"sha":"main/../../x"}"#),
        Err(HubError::Unreadable)
    ));
}

#[test]
fn names_are_checked_before_they_reach_a_url_or_a_path() {
    assert!(RepoId::parse("Qwen/Qwen3-8B-GGUF").is_some());
    for bad in [
        "", "a", "a/", "/b", "a/b/c", "../b", "a/..", "a b/c", "a/b?x=1", "a/b#c",
    ] {
        assert!(RepoId::parse(bad).is_none(), "{bad}");
    }
    assert!(file_path_ok("Q4/x.gguf"));
    assert!(!file_path_ok("x.bin"));
    assert!(!file_path_ok("C:/x.gguf"));
    assert!(!file_path_ok("a//x.gguf"));
    assert!(is_split("model-00001-of-00003.gguf"));
    assert!(!is_split("model-Q4_K_M.gguf"));
    assert_eq!(quant("Qwen3-8B-Q4_K_M.gguf"), Some("Q4_K_M"));
    assert_eq!(quant("gpt-oss-20b-MXFP4.gguf"), Some("MXFP4"));
    assert_eq!(quant("Qwen3.8-27B-UD-IQ2_XXS.gguf"), Some("IQ2_XXS"));
    assert_eq!(quant("model.gguf"), None);
    assert_eq!(encode("qwen 3 coder/ё"), "qwen%203%20coder%2F%D1%91");
}

#[test]
fn search_results_carry_size_and_kinds() {
    let json = br#"[
        {"id":"a/Big-Uncensored-GGUF","downloads":5,"likes":1,"tags":["gguf","abliterated"],
         "pipeline_tag":"image-text-to-text","gguf":{"total":27000000000,"chat_template":"x"}},
        {"id":"b/Proj-GGUF","downloads":9,"tags":["gguf","code","reasoning"],"gguf":{"total":26000000}},
        {"id":"c/Plain-GGUF","downloads":7},
        {"id":"d/Image-GGUF","downloads":7,"pipeline_tag":"text-to-image"},
        {"id":"e/Voice-GGUF","downloads":7,"pipeline_tag":"text-to-speech"}
    ]"#;
    let hits = parse_search(json).unwrap();
    // Models that do not answer in text are not offered.
    assert_eq!(hits.len(), 3);
    assert_eq!(hits[0].params, Some(27_000_000_000));
    assert_eq!(hits[0].kinds, vec![Kind::Uncensored, Kind::Vision]);
    // A projector's count is not the model's.
    assert_eq!(hits[1].params, None);
    assert_eq!(hits[1].kinds, vec![Kind::Coding, Kind::Reasoning]);
    assert_eq!(hits[2].params, None);
    assert!(hits[2].kinds.is_empty());
}

#[test]
fn a_kind_with_several_tags_asks_once_per_tag_and_merges() {
    let query = Query {
        text: "qwen 3".into(),
        sort: Sort::Likes,
        kinds: vec![Kind::Uncensored, Kind::Vision],
    };
    let urls = search_urls(&query);
    assert_eq!(urls.len(), 2);
    assert!(urls.iter().all(|u| u.contains("sort=likes")
        && u.contains("search=qwen%203")
        && u.contains("&pipeline_tag=image-text-to-text")));
    assert!(urls[0].ends_with("&filter=uncensored&pipeline_tag=image-text-to-text"));
    assert!(urls[1].ends_with("&filter=abliterated&pipeline_tag=image-text-to-text"));

    let hit = |id: &str, likes: u64, kinds: Vec<Kind>| Hit {
        id: RepoId::parse(id).unwrap(),
        downloads: 0,
        likes,
        license: None,
        params: None,
        kinds,
    };
    let both = vec![Kind::Uncensored, Kind::Vision];
    let merged = merge(
        vec![
            hit("a/x", 1, both.clone()),
            hit("b/y", 9, both.clone()),
            hit("a/x", 1, both),
            hit("c/z", 5, vec![Kind::Uncensored]),
        ],
        &query,
    );
    let ids: Vec<String> = merged.iter().map(|h| h.id.to_string()).collect();
    assert_eq!(ids, ["b/y", "a/x"]);
}
